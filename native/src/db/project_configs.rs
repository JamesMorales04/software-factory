use super::*;

use crate::lead::{
    DocumentationBaseline, LicensePolicy, ProjectConfig, ProjectEnvironmentConfig, QualityPolicy,
    validate_repository_paths, validate_taxonomy_tokens,
};
use crate::manifest_adapters::DependencyPolicy;
use chrono::Utc;
use sqlx_sqlite::SqliteConnection;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct NewProjectConfig {
    pub expected_revision: u32,
    /// Optional outer scope restriction. An omitted/empty list means the
    /// whole repository except hard exclusions and `excluded_paths`.
    #[serde(default)]
    pub allowed_paths: Vec<String>,
    #[serde(default)]
    pub excluded_paths: Vec<String>,
    #[serde(default)]
    pub capabilities: Vec<String>,
    #[serde(default)]
    pub quality_profile: QualityPolicy,
    #[serde(default)]
    pub license_policy: LicensePolicy,
    #[serde(default)]
    pub dependencies: Option<DependencyPolicy>,
    #[serde(default)]
    pub environment: Option<ProjectEnvironmentConfig>,
    #[serde(default)]
    pub documentation_baseline: DocumentationBaseline,
    #[serde(default)]
    pub platforms: Vec<String>,
    #[serde(default)]
    pub planning: crate::planning::route::PlanningWorkflowPolicy,
    pub active: bool,
}

impl Database {
    pub async fn project_config(&self, project_id: &str) -> Result<ProjectConfig, Error> {
        let mut connection = self.pool.acquire().await?;
        load_project_config(&mut connection, project_id).await
    }

    pub async fn update_project_config(
        &self,
        project_id: &str,
        input: &NewProjectConfig,
    ) -> Result<ProjectConfig, Error> {
        if input.expected_revision == 0 {
            return Err(Error::Invalid("project config revision"));
        }
        let allowed_paths = normalize_allowed_paths(&input.allowed_paths)?;
        crate::project_policy::validate_excluded_paths(&input.excluded_paths)
            .map_err(|error| Error::Validation(error.to_string()))?;
        validate_taxonomy_tokens("capabilities", &input.capabilities)
            .map_err(|error| Error::Validation(error.to_string()))?;
        input
            .quality_profile
            .validate()
            .map_err(|error| Error::Validation(error.to_string()))?;
        input
            .license_policy
            .validate()
            .map_err(|error| Error::Validation(error.to_string()))?;
        if let Some(dependencies) = &input.dependencies {
            dependencies
                .validate()
                .map_err(|error| Error::Validation(error.to_string()))?;
        }
        if let Some(environment) = &input.environment {
            environment
                .validate()
                .map_err(|error| Error::Validation(error.to_string()))?;
        }
        input
            .documentation_baseline
            .validate()
            .map_err(|error| Error::Validation(error.to_string()))?;
        crate::runtime_config::validate_platforms(&input.platforms).map_err(Error::Validation)?;
        input.planning.validate().map_err(Error::Validation)?;
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin().await?;
        let current = load_project_config(&mut transaction, project_id).await?;
        if current.revision != input.expected_revision {
            return Err(Error::Conflict("project config revision is stale"));
        }
        let repository: (String,) =
            sqlx::query_as::query_as("SELECT repository FROM projects WHERE id=?1")
                .bind(project_id)
                .fetch_optional(&mut *transaction)
                .await?
                .ok_or(Error::NotFound)?;
        let repository = repository.0;
        let base_commit: (String,) =
            sqlx::query_as::query_as("SELECT base_commit FROM projects WHERE id=?1")
                .bind(project_id)
                .fetch_one(&mut *transaction)
                .await?;
        let base_commit = base_commit.0;
        let mut next = current;
        next.revision = next
            .revision
            .checked_add(1)
            .ok_or(Error::Constraint("project config revision overflow".into()))?;
        next.repository = repository;
        next.base_commit = base_commit;
        next.allowed_paths = allowed_paths;
        next.excluded_paths = input.excluded_paths.clone();
        next.capabilities = input.capabilities.clone();
        next.quality_profile = input.quality_profile.clone();
        next.license_policy = input.license_policy.clone();
        if let Some(dependencies) = &input.dependencies {
            next.dependencies = dependencies.clone();
        }
        if let Some(environment) = &input.environment {
            next.environment = environment.clone();
        }
        next.documentation_baseline = input.documentation_baseline.clone();
        next.platforms = input.platforms.clone();
        next.planning = input.planning.clone();
        next.active = input.active;
        next.updated_at = Utc::now().to_rfc3339();
        next.config_hash = next.compute_hash();
        write_project_config(&mut transaction, &next).await?;
        record_event(
            &mut transaction,
            project_id,
            "project.config_updated",
            &format!("revision={} hash={}", next.revision, next.config_hash),
        )
        .await?;
        transaction.commit().await?;
        Ok(next)
    }

    /// Advance the Project base to the exact candidate under repair. The
    /// candidate is already a Factory-authored commit; the new config revision
    /// keeps the same scope and quality policy and records a new hash.
    pub async fn advance_project_base_for_repair(
        &self,
        project_id: &str,
        candidate_commit: &str,
        expected_config_revision: u32,
    ) -> Result<ProjectConfig, Error> {
        if candidate_commit.len() != 40
            || !candidate_commit
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit())
        {
            return Err(Error::Invalid("repair candidate commit"));
        }
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin().await?;
        let current = load_project_config(&mut transaction, project_id).await?;
        if current.revision != expected_config_revision {
            return Err(Error::Conflict("project config revision is stale"));
        }
        let (repository,): (String,) =
            sqlx::query_as::query_as("SELECT repository FROM projects WHERE id=?1")
                .bind(project_id)
                .fetch_one(&mut *transaction)
                .await?;
        if !crate::workspace::is_ancestor(
            std::path::Path::new(&repository),
            &current.base_commit,
            candidate_commit,
        )
        .map_err(|error| Error::Validation(error.to_string()))?
        {
            return Err(Error::Conflict(
                "repair candidate is not on the current Project base lineage",
            ));
        }
        sqlx::query::query("UPDATE projects SET base_commit=?1 WHERE id=?2")
            .bind(candidate_commit)
            .bind(project_id)
            .execute(&mut *transaction)
            .await?;
        let mut next = current;
        next.revision = next
            .revision
            .checked_add(1)
            .ok_or(Error::Constraint("project config revision overflow".into()))?;
        next.base_commit = candidate_commit.into();
        next.updated_at = Utc::now().to_rfc3339();
        next.config_hash = next.compute_hash();
        write_project_config(&mut transaction, &next).await?;
        record_event(
            &mut transaction,
            project_id,
            "project.config_updated",
            &format!(
                "repair_base_candidate={} revision={}",
                candidate_commit, next.revision
            ),
        )
        .await?;
        transaction.commit().await?;
        Ok(next)
    }

    /// Advance the Project base to a remote commit only when it is a
    /// fast-forward descendant of the current base. The write is a new
    /// versioned project-config revision with a fencing revision and an audit
    /// event in one transaction. Replaying the current base is idempotent.
    pub async fn advance_project_base_for_remote_sync(
        &self,
        project_id: &str,
        remote_commit: &str,
        expected_config_revision: u32,
    ) -> Result<ProjectConfig, Error> {
        if !crate::project_import::is_commit_id(remote_commit) {
            return Err(Error::Invalid("remote sync commit"));
        }
        let remote_commit = remote_commit.to_ascii_lowercase();
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin().await?;
        let current = load_project_config(&mut transaction, project_id).await?;
        if current.base_commit.eq_ignore_ascii_case(&remote_commit) {
            transaction.commit().await?;
            return Ok(current);
        }
        if current.revision != expected_config_revision {
            return Err(Error::Conflict("project config revision is stale"));
        }
        let (repository,): (String,) =
            sqlx::query_as::query_as("SELECT repository FROM projects WHERE id=?1")
                .bind(project_id)
                .fetch_one(&mut *transaction)
                .await?;
        if !crate::workspace::is_ancestor(
            std::path::Path::new(&repository),
            &current.base_commit,
            &remote_commit,
        )
        .map_err(|error| Error::Validation(error.to_string()))?
        {
            return Err(Error::Conflict(
                "remote sync commit is not a descendant of the current Project base",
            ));
        }
        sqlx::query::query("UPDATE projects SET base_commit=?1 WHERE id=?2")
            .bind(&remote_commit)
            .bind(project_id)
            .execute(&mut *transaction)
            .await?;
        let mut next = current;
        next.revision = next
            .revision
            .checked_add(1)
            .ok_or(Error::Constraint("project config revision overflow".into()))?;
        next.repository = repository;
        next.base_commit = remote_commit.clone();
        next.updated_at = Utc::now().to_rfc3339();
        next.config_hash = next.compute_hash();
        write_project_config(&mut transaction, &next).await?;
        record_event(
            &mut transaction,
            project_id,
            "project.base_advanced",
            &format!(
                "remote_sync_commit={} revision={}",
                remote_commit, next.revision
            ),
        )
        .await?;
        transaction.commit().await?;
        Ok(next)
    }

    /// Advance the Project base to the exact merge commit that a Factory
    /// delivery recorded on the protected default branch. The write is a new
    /// versioned project-config revision with a fencing revision/base guard and
    /// an audit event; it never rewrites a historical revision or accepts a
    /// non-default branch. A duplicate call for the same merge is idempotent
    /// and leaves the revision unchanged.
    ///
    /// The caller must have proved Git ancestry first: this method cannot prove
    /// that `merge_commit_sha` descends from `expected_base_commit`. It does
    /// require the exact expected base, so a concurrent advancement cannot be
    /// overwritten with an older merge.
    pub async fn advance_project_base_after_merged_delivery(
        &self,
        project_id: &str,
        merge_commit_sha: &str,
        default_branch: &str,
        expected_config_revision: u32,
        expected_base_commit: &str,
    ) -> Result<ProjectConfig, Error> {
        if merge_commit_sha.len() != 40
            || !merge_commit_sha
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit())
            || expected_base_commit.len() != 40
            || !expected_base_commit
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit())
            || default_branch.trim().is_empty()
            || default_branch.len() > 255
        {
            return Err(Error::Invalid("merged delivery base"));
        }
        let merge_commit_sha = merge_commit_sha.to_ascii_lowercase();
        let expected_base_commit = expected_base_commit.to_ascii_lowercase();
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let current = match load_project_config(&mut transaction, project_id).await {
            Ok(config) => config,
            Err(Error::NotFound) => {
                self.ensure_project_config(&mut transaction, project_id)
                    .await?
            }
            Err(error) => return Err(error),
        };
        if current.base_commit.eq_ignore_ascii_case(&merge_commit_sha) {
            transaction.commit().await?;
            return Ok(current);
        }
        if !current
            .base_commit
            .eq_ignore_ascii_case(&expected_base_commit)
        {
            return Err(Error::Conflict("project base is stale"));
        }
        if current.revision != expected_config_revision {
            return Err(Error::Conflict("project config revision is stale"));
        }
        let project: Option<(String, String)> =
            sqlx::query_as::query_as("SELECT default_branch,repository FROM projects WHERE id=?1")
                .bind(project_id)
                .fetch_optional(&mut *transaction)
                .await?;
        let Some((project_default_branch, repository)) = project else {
            return Err(Error::NotFound);
        };
        let effective_branch = if project_default_branch.trim().is_empty() {
            let binding: Option<(String,)> = sqlx::query_as::query_as(
                "SELECT default_branch FROM project_github_bindings WHERE project_id=?1",
            )
            .bind(project_id)
            .fetch_optional(&mut *transaction)
            .await?;
            binding.map(|(branch,)| branch).unwrap_or_default()
        } else {
            project_default_branch
        };
        if effective_branch != default_branch {
            return Err(Error::Conflict(
                "merged delivery did not target the Project default branch",
            ));
        }
        let changed =
            sqlx::query::query("UPDATE projects SET base_commit=?1 WHERE id=?2 AND base_commit=?3")
                .bind(&merge_commit_sha)
                .bind(project_id)
                .bind(&expected_base_commit)
                .execute(&mut *transaction)
                .await?
                .rows_affected();
        if changed != 1 {
            return Err(Error::Conflict("project base changed during advancement"));
        }
        let mut next = current;
        next.revision = next
            .revision
            .checked_add(1)
            .ok_or(Error::Constraint("project config revision overflow".into()))?;
        next.repository = repository;
        next.base_commit = merge_commit_sha.clone();
        next.updated_at = Utc::now().to_rfc3339();
        next.config_hash = next.compute_hash();
        write_project_config(&mut transaction, &next).await?;
        record_event(
            &mut transaction,
            project_id,
            "project.base_advanced",
            &format!(
                "merge_commit={} branch={} revision={}",
                merge_commit_sha, default_branch, next.revision
            ),
        )
        .await?;
        transaction.commit().await?;
        Ok(next)
    }

    pub(super) async fn ensure_project_config(
        &self,
        transaction: &mut SqliteConnection,
        project_id: &str,
    ) -> Result<ProjectConfig, Error> {
        match load_project_config(transaction, project_id).await {
            Ok(config) => Ok(config),
            Err(Error::NotFound) => {
                let repository: (String,) =
                    sqlx::query_as::query_as("SELECT repository FROM projects WHERE id=?1")
                        .bind(project_id)
                        .fetch_optional(&mut *transaction)
                        .await?
                        .ok_or(Error::NotFound)?;
                let repository = repository.0;
                let base_commit: (String,) =
                    sqlx::query_as::query_as("SELECT base_commit FROM projects WHERE id=?1")
                        .bind(project_id)
                        .fetch_one(&mut *transaction)
                        .await?;
                let base_commit = base_commit.0;
                let config = ProjectConfig {
                    project_id: project_id.into(),
                    revision: 1,
                    config_hash: String::new(),
                    repository,
                    base_commit,
                    allowed_paths: vec![".".into()],
                    excluded_paths: Vec::new(),
                    capabilities: Vec::new(),
                    quality_profile: QualityPolicy::default(),
                    license_policy: LicensePolicy::default(),
                    dependencies: DependencyPolicy::default(),
                    environment: ProjectEnvironmentConfig::default(),
                    documentation_baseline: DocumentationBaseline::default(),
                    platforms: Vec::new(),
                    planning: crate::planning::route::PlanningWorkflowPolicy::default(),
                    active: true,
                    updated_at: Utc::now().to_rfc3339(),
                };
                let config = ProjectConfig {
                    config_hash: config.compute_hash(),
                    ..config
                };
                write_project_config(transaction, &config).await?;
                Ok(config)
            }
            Err(error) => Err(error),
        }
    }
}

fn normalize_allowed_paths(paths: &[String]) -> Result<Vec<String>, Error> {
    if paths.is_empty() {
        return Ok(vec![".".to_owned()]);
    }
    validate_repository_paths("allowedPaths", paths)
        .map_err(|error| Error::Validation(error.to_string()))?;
    Ok(paths.to_vec())
}

pub(crate) async fn load_project_config(
    connection: &mut SqliteConnection,
    project_id: &str,
) -> Result<ProjectConfig, Error> {
    use sqlx::row::Row;
    let row = sqlx::query::query(
        "SELECT project_id,revision,config_hash,repository,base_commit,allowed_paths_json,
                excluded_paths_json,capabilities_json,quality_policy_json,license_policy_json,
                dependencies_json,environment_dynamic_tools_json,
                documentation_baseline_json,platforms_json,planning_policy_json,
                active,updated_at
         FROM project_configs WHERE project_id=?1",
    )
    .bind(project_id)
    .fetch_optional(&mut *connection)
    .await?;
    let Some(row) = row else {
        return Err(Error::NotFound);
    };
    let paths: String = row.try_get("allowed_paths_json")?;
    let excluded: String = row
        .try_get::<String, _>("excluded_paths_json")
        .unwrap_or_else(|_| "[]".into());
    let capabilities: String = row.try_get("capabilities_json")?;
    let active: i64 = row.try_get("active")?;
    let quality: String = row.try_get("quality_policy_json")?;
    let license: String = row.try_get("license_policy_json")?;
    let dependencies: String = row.try_get("dependencies_json")?;
    let dynamic_tools: String = row.try_get("environment_dynamic_tools_json")?;
    let documentation_baseline: String = row
        .try_get::<String, _>("documentation_baseline_json")
        .unwrap_or_else(|_| "\"none\"".into());
    let platforms: String = row
        .try_get::<String, _>("platforms_json")
        .unwrap_or_else(|_| "[]".into());
    let planning: String = row
        .try_get::<String, _>("planning_policy_json")
        .unwrap_or_else(|_| "{}".into());
    let excluded_paths = if excluded.trim().is_empty() {
        Vec::new()
    } else {
        serde_json::from_str(&excluded)
            .map_err(|_| Error::Invalid("stored project excluded paths"))?
    };
    let config = ProjectConfig {
        project_id: row.try_get("project_id")?,
        revision: u32::try_from(row.try_get::<i64, _>("revision")?)
            .map_err(|_| Error::Invalid("stored project config revision"))?,
        config_hash: row.try_get("config_hash")?,
        repository: row.try_get("repository")?,
        base_commit: row.try_get("base_commit")?,
        allowed_paths: serde_json::from_str(&paths)
            .map_err(|_| Error::Invalid("stored project allowed paths"))?,
        excluded_paths,
        capabilities: serde_json::from_str(&capabilities)
            .map_err(|_| Error::Invalid("stored project capabilities"))?,
        quality_profile: serde_json::from_str(&quality)
            .map_err(|_| Error::Invalid("stored project quality policy"))?,
        license_policy: serde_json::from_str(&license)
            .map_err(|_| Error::Invalid("stored project license policy"))?,
        dependencies: if dependencies.trim().is_empty() {
            DependencyPolicy::default()
        } else {
            serde_json::from_str(&dependencies)
                .map_err(|_| Error::Invalid("stored project dependency policy"))?
        },
        environment: ProjectEnvironmentConfig {
            dynamic_tools: if dynamic_tools.trim().is_empty() {
                crate::lead::DynamicToolsConfig::default()
            } else {
                serde_json::from_str(&dynamic_tools)
                    .map_err(|_| Error::Invalid("stored project dynamic tools config"))?
            },
        },
        documentation_baseline: serde_json::from_str(&documentation_baseline)
            .map_err(|_| Error::Invalid("stored project documentation baseline"))?,
        platforms: if platforms.trim().is_empty() {
            Vec::new()
        } else {
            serde_json::from_str(&platforms)
                .map_err(|_| Error::Invalid("stored project platforms"))?
        },
        planning: if planning.trim().is_empty() {
            crate::planning::route::PlanningWorkflowPolicy::default()
        } else {
            serde_json::from_str(&planning)
                .map_err(|_| Error::Invalid("stored project planning policy"))?
        },
        active: active == 1,
        updated_at: row.try_get("updated_at")?,
    };
    config
        .quality_profile
        .validate()
        .map_err(|error| Error::Validation(error.to_string()))?;
    config
        .license_policy
        .validate()
        .map_err(|error| Error::Validation(error.to_string()))?;
    config
        .dependencies
        .validate()
        .map_err(|error| Error::Validation(error.to_string()))?;
    config
        .environment
        .validate()
        .map_err(|error| Error::Validation(error.to_string()))?;
    config
        .documentation_baseline
        .validate()
        .map_err(|error| Error::Validation(error.to_string()))?;
    crate::runtime_config::validate_platforms(&config.platforms).map_err(Error::Validation)?;
    config.planning.validate().map_err(Error::Validation)?;
    validate_taxonomy_tokens("capabilities", &config.capabilities)
        .map_err(|error| Error::Validation(error.to_string()))?;
    if config.config_hash != config.compute_hash() {
        return Err(Error::Conflict(
            "stored project config hash is inconsistent",
        ));
    }
    Ok(config)
}

pub(super) async fn write_project_config(
    transaction: &mut SqliteConnection,
    config: &ProjectConfig,
) -> Result<(), Error> {
    let paths = serde_json::to_string(&config.allowed_paths)
        .map_err(|_| Error::Invalid("project allowed paths encoding"))?;
    let excluded_paths = serde_json::to_string(&config.excluded_paths)
        .map_err(|_| Error::Invalid("project excluded paths encoding"))?;
    let capabilities = serde_json::to_string(&config.capabilities)
        .map_err(|_| Error::Invalid("project capabilities encoding"))?;
    let quality = serde_json::to_string(&config.quality_profile)
        .map_err(|_| Error::Invalid("project quality policy encoding"))?;
    let license = serde_json::to_string(&config.license_policy)
        .map_err(|_| Error::Invalid("project license policy encoding"))?;
    let dependencies = serde_json::to_string(&config.dependencies)
        .map_err(|_| Error::Invalid("project dependency policy encoding"))?;
    let dynamic_tools = serde_json::to_string(&config.environment.dynamic_tools)
        .map_err(|_| Error::Invalid("project dynamic tools config encoding"))?;
    let documentation_baseline = serde_json::to_string(&config.documentation_baseline)
        .map_err(|_| Error::Invalid("project documentation baseline encoding"))?;
    let platforms = serde_json::to_string(&config.platforms)
        .map_err(|_| Error::Invalid("project platforms encoding"))?;
    let planning = serde_json::to_string(&config.planning)
        .map_err(|_| Error::Invalid("project planning policy encoding"))?;
    sqlx::query::query(
        "INSERT INTO project_configs
         (project_id,revision,config_hash,repository,base_commit,allowed_paths_json,
          excluded_paths_json,capabilities_json,quality_policy_json,license_policy_json,
          dependencies_json,environment_dynamic_tools_json,
          documentation_baseline_json,platforms_json,planning_policy_json,
          active,updated_at)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17)
         ON CONFLICT(project_id) DO UPDATE SET
           revision=excluded.revision,config_hash=excluded.config_hash,
           repository=excluded.repository,base_commit=excluded.base_commit,
           allowed_paths_json=excluded.allowed_paths_json,
           excluded_paths_json=excluded.excluded_paths_json,
           capabilities_json=excluded.capabilities_json,
           quality_policy_json=excluded.quality_policy_json,
           license_policy_json=excluded.license_policy_json,
           dependencies_json=excluded.dependencies_json,
           environment_dynamic_tools_json=excluded.environment_dynamic_tools_json,
           documentation_baseline_json=excluded.documentation_baseline_json,
           platforms_json=excluded.platforms_json,
           planning_policy_json=excluded.planning_policy_json,
           active=excluded.active,updated_at=excluded.updated_at",
    )
    .bind(&config.project_id)
    .bind(i64::from(config.revision))
    .bind(&config.config_hash)
    .bind(&config.repository)
    .bind(&config.base_commit)
    .bind(paths)
    .bind(excluded_paths)
    .bind(capabilities)
    .bind(quality)
    .bind(license)
    .bind(dependencies)
    .bind(dynamic_tools)
    .bind(documentation_baseline)
    .bind(platforms)
    .bind(planning)
    .bind(i64::from(config.active))
    .bind(&config.updated_at)
    .execute(&mut *transaction)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn fixture() -> (std::path::PathBuf, Database, String) {
        let root =
            std::env::temp_dir().join(format!("factory-project-config-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let repo = root.join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        for args in [
            vec!["init", "-q"],
            vec!["config", "user.email", "fixture@example.invalid"],
            vec!["config", "user.name", "Fixture"],
            vec!["commit", "--allow-empty", "-qm", "base"],
            vec!["commit", "--allow-empty", "-qm", "candidate"],
        ] {
            let output = std::process::Command::new("git")
                .args(args)
                .current_dir(&repo)
                .output()
                .unwrap();
            assert!(output.status.success());
        }
        let base = String::from_utf8(
            std::process::Command::new("git")
                .args(["rev-parse", "HEAD~1"])
                .current_dir(&repo)
                .output()
                .unwrap()
                .stdout,
        )
        .unwrap()
        .trim()
        .to_owned();
        let candidate = String::from_utf8(
            std::process::Command::new("git")
                .args(["rev-parse", "HEAD"])
                .current_dir(&repo)
                .output()
                .unwrap()
                .stdout,
        )
        .unwrap()
        .trim()
        .to_owned();
        let path = root.join("factory.sqlite");
        let db = Database::open(&path).await.unwrap();
        sqlx::query::query(
            "INSERT INTO projects(id,repository,base_commit,created_at,identity,default_branch)
             VALUES (?1,?2,?3,?4,'','main')",
        )
        .bind("project")
        .bind(repo.to_string_lossy().as_ref())
        .bind(&base)
        .bind(Utc::now().to_rfc3339())
        .execute(&db.pool)
        .await
        .unwrap();
        let mut connection = db.pool.acquire().await.unwrap();
        db.ensure_project_config(&mut connection, "project")
            .await
            .unwrap();
        drop(connection);
        (path, db, candidate)
    }

    #[tokio::test]
    async fn repair_base_advances_the_project_and_config_with_stale_fencing() {
        let (path, db, candidate) = fixture().await;
        let advanced = db
            .advance_project_base_for_repair("project", &candidate, 1)
            .await
            .unwrap();
        assert_eq!(advanced.revision, 2);
        assert_eq!(advanced.base_commit, candidate);
        assert_eq!(advanced.config_hash, advanced.compute_hash());
        let stored: (String,) =
            sqlx::query_as::query_as("SELECT base_commit FROM projects WHERE id='project'")
                .fetch_one(&db.pool)
                .await
                .unwrap();
        assert_eq!(stored.0, candidate);
        assert!(matches!(
            db.advance_project_base_for_repair("project", &"d".repeat(40), 1)
                .await,
            Err(Error::Conflict(_))
        ));
        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    fn git_in(repository: &str, args: &[&str]) -> String {
        let output = std::process::Command::new("git")
            .arg("-C")
            .arg(repository)
            .args(args)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    }

    #[tokio::test]
    async fn remote_sync_advances_base_only_for_fast_forward_descendants() {
        let (path, db, candidate) = fixture().await;
        let initial = db.project_config("project").await.unwrap();
        let advanced = db
            .advance_project_base_for_remote_sync("project", &candidate, initial.revision)
            .await
            .unwrap();
        assert_eq!(advanced.revision, 2);
        assert_eq!(advanced.base_commit, candidate);
        assert_eq!(advanced.config_hash, advanced.compute_hash());
        assert_ne!(advanced.config_hash, initial.config_hash);
        let stored: (String,) =
            sqlx::query_as::query_as("SELECT base_commit FROM projects WHERE id='project'")
                .fetch_one(&db.pool)
                .await
                .unwrap();
        assert_eq!(stored.0, candidate);
        let events: Vec<(String, String)> = sqlx::query_as::query_as(
            "SELECT kind,detail FROM events WHERE subject_id='project' ORDER BY sequence",
        )
        .fetch_all(&db.pool)
        .await
        .unwrap();
        assert!(events.iter().any(|(kind, detail)| {
            kind == "project.base_advanced"
                && detail == &format!("remote_sync_commit={candidate} revision=2")
        }));

        let replay = db
            .advance_project_base_for_remote_sync("project", &candidate, 999)
            .await
            .unwrap();
        assert_eq!(replay.revision, 2);

        let repository = advanced.repository.clone();
        git_in(&repository, &["commit", "--allow-empty", "-qm", "next"]);
        let next = git_in(&repository, &["rev-parse", "HEAD"]);
        assert!(matches!(
            db.advance_project_base_for_remote_sync("project", &next, initial.revision)
                .await,
            Err(Error::Conflict(_))
        ));
        let advanced_again = db
            .advance_project_base_for_remote_sync("project", &next, advanced.revision)
            .await
            .unwrap();
        assert_eq!(advanced_again.revision, 3);
        assert_eq!(advanced_again.base_commit, next);
        assert_eq!(advanced_again.config_hash, advanced_again.compute_hash());

        let tree = git_in(&repository, &["rev-parse", "HEAD^{tree}"]);
        let unrelated = git_in(&repository, &["commit-tree", &tree, "-m", "unrelated"]);
        assert!(matches!(
            db.advance_project_base_for_remote_sync(
                "project",
                &unrelated,
                advanced_again.revision,
            )
            .await,
            Err(Error::Conflict(_))
        ));
        assert_eq!(
            db.project_config("project").await.unwrap().base_commit,
            next
        );
        assert!(matches!(
            db.advance_project_base_for_remote_sync("project", "HEAD", 3)
                .await,
            Err(Error::Invalid(_))
        ));
        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn merged_delivery_advances_the_base_only_for_the_default_branch() {
        let (path, db, _candidate) = fixture().await;
        let merge = "e".repeat(40);
        let initial = db.project_config("project").await.unwrap();
        let advanced = db
            .advance_project_base_after_merged_delivery(
                "project",
                &merge,
                "main",
                initial.revision,
                &initial.base_commit,
            )
            .await
            .unwrap();
        assert_eq!(advanced.revision, 2);
        assert_eq!(advanced.base_commit, merge);
        assert_eq!(advanced.config_hash, advanced.compute_hash());
        let stored: (String,) =
            sqlx::query_as::query_as("SELECT base_commit FROM projects WHERE id='project'")
                .fetch_one(&db.pool)
                .await
                .unwrap();
        assert_eq!(stored.0, merge);

        // Replaying the same exact merge is idempotent and does not append a
        // second config revision.
        let replay = db
            .advance_project_base_after_merged_delivery("project", &merge, "main", 999, &merge)
            .await
            .unwrap();
        assert_eq!(replay.revision, 2);

        // A non-default branch never advances the Project base.
        assert!(matches!(
            db.advance_project_base_after_merged_delivery(
                "project",
                &"f".repeat(40),
                "release",
                advanced.revision,
                &advanced.base_commit,
            )
            .await,
            Err(Error::Conflict(_))
        ));
        // A stale revision fence is refused instead of overwriting a newer
        // Project config revision.
        assert!(matches!(
            db.advance_project_base_after_merged_delivery(
                "project",
                &"f".repeat(40),
                "main",
                initial.revision,
                &advanced.base_commit,
            )
            .await,
            Err(Error::Conflict(_))
        ));
        // A stale base expectation is refused even when the revision happens
        // to match; the conditional update is the final fence.
        assert!(matches!(
            db.advance_project_base_after_merged_delivery(
                "project",
                &"f".repeat(40),
                "main",
                advanced.revision,
                &initial.base_commit,
            )
            .await,
            Err(Error::Conflict(_))
        ));
        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn default_config_is_hashed_and_updates_require_the_current_revision() {
        let (path, db, _candidate) = fixture().await;
        let initial = db.project_config("project").await.unwrap();
        assert_eq!(initial.revision, 1);
        assert_eq!(initial.allowed_paths, vec![".".to_string()]);
        assert!(initial.excluded_paths.is_empty());
        assert_eq!(initial.config_hash, initial.compute_hash());
        assert!(initial.active);
        let update = NewProjectConfig {
            expected_revision: 1,
            allowed_paths: vec!["src".into()],
            excluded_paths: vec!["generated".into(), "*.snap".into()],
            capabilities: vec!["repository-edit".to_string()],
            quality_profile: QualityPolicy {
                required_kinds: vec![
                    "format".into(),
                    "test".into(),
                    "functional".into(),
                    "negative".into(),
                ],
                required_tags: Vec::new(),
            },
            license_policy: crate::lead::LicensePolicy::default(),
            active: true,
            dependencies: None,
            environment: None,
            documentation_baseline: Default::default(),
            platforms: Vec::new(),
            planning: Default::default(),
        };
        let next = db.update_project_config("project", &update).await.unwrap();
        assert_eq!(next.revision, 2);
        assert_eq!(next.excluded_paths, vec!["generated", "*.snap"]);
        assert_ne!(next.config_hash, initial.config_hash);
        assert_eq!(next.config_hash, next.compute_hash());
        let loaded = db.project_config("project").await.unwrap();
        assert_eq!(loaded, next);
        assert!(matches!(
            db.update_project_config("project", &update).await,
            Err(Error::Conflict(_))
        ));
        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn dependency_policy_is_validated_hashed_and_round_trips() {
        let (path, db, _candidate) = fixture().await;
        let initial = db.project_config("project").await.unwrap();
        assert_eq!(initial.dependencies.mode, "AUTO");
        assert!(initial.dependencies.registries.is_empty());
        let updated = db
            .update_project_config(
                "project",
                &NewProjectConfig {
                    expected_revision: initial.revision,
                    allowed_paths: initial.allowed_paths.clone(),
                    excluded_paths: initial.excluded_paths.clone(),
                    capabilities: initial.capabilities.clone(),
                    quality_profile: initial.quality_profile.clone(),
                    license_policy: initial.license_policy.clone(),
                    dependencies: Some(crate::manifest_adapters::DependencyPolicy {
                        mode: "BROKERED_FETCH".into(),
                        adapters: vec!["pnpm".into()],
                        excluded_adapters: vec!["cargo".into()],
                        manifest_paths: vec!["web".into()],
                        ignored_paths: vec!["vendor".into()],
                        registries: vec!["https://registry.npmjs.org/".into()],
                        egress_hosts: vec!["registry.npmjs.org:443".into()],
                    }),
                    environment: None,
                    active: true,
                    documentation_baseline: Default::default(),
                    platforms: Vec::new(),
                    planning: Default::default(),
                },
            )
            .await
            .unwrap();
        assert_eq!(updated.dependencies.mode, "BROKERED_FETCH");
        assert_ne!(updated.config_hash, initial.config_hash);
        assert_eq!(updated.config_hash, updated.compute_hash());
        let loaded = db.project_config("project").await.unwrap();
        assert_eq!(loaded.dependencies.adapters, vec!["pnpm"]);
        assert_eq!(
            loaded.dependencies.egress_hosts,
            vec!["registry.npmjs.org:443"]
        );

        let mut invalid = updated.clone();
        invalid.dependencies.mode = "CARGO_ONLY".into();
        let invalid_input = NewProjectConfig {
            expected_revision: loaded.revision,
            allowed_paths: invalid.allowed_paths,
            excluded_paths: invalid.excluded_paths,
            capabilities: invalid.capabilities,
            quality_profile: invalid.quality_profile,
            license_policy: invalid.license_policy,
            dependencies: Some(invalid.dependencies),
            environment: None,
            active: true,
            documentation_baseline: Default::default(),
            platforms: Vec::new(),
            planning: Default::default(),
        };
        assert!(
            db.update_project_config("project", &invalid_input)
                .await
                .is_err()
        );
        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn project_config_rejects_unsafe_excluded_paths_and_defaults_omitted() {
        let (path, db, _candidate) = fixture().await;
        let invalid = NewProjectConfig {
            expected_revision: 1,
            allowed_paths: vec![".".into()],
            excluded_paths: vec!["../escape".into()],
            capabilities: vec!["repository-edit".to_string()],
            quality_profile: QualityPolicy {
                required_kinds: vec![
                    "build".into(),
                    "test".into(),
                    "functional".into(),
                    "negative".into(),
                ],
                required_tags: Vec::new(),
            },
            license_policy: crate::lead::LicensePolicy::default(),
            active: true,
            dependencies: None,
            environment: None,
            documentation_baseline: Default::default(),
            platforms: Vec::new(),
            planning: Default::default(),
        };
        assert!(matches!(
            db.update_project_config("project", &invalid).await,
            Err(Error::Validation(_))
        ));
        let stored = db.project_config("project").await.unwrap();
        assert_eq!(stored.revision, 1);
        assert_eq!(stored.allowed_paths, vec![".".to_string()]);
        assert!(stored.excluded_paths.is_empty());

        let omitted: NewProjectConfig = serde_json::from_value(serde_json::json!({
            "expectedRevision": 1,
            "allowedPaths": ["src"],
            "capabilities": ["repository-edit"],
            "qualityProfile": {"requiredKinds": ["build", "test", "functional", "negative"], "requiredTags": []},
            "active": true,
        }))
        .unwrap();
        assert!(omitted.excluded_paths.is_empty());
        let updated = db.update_project_config("project", &omitted).await.unwrap();
        assert!(updated.excluded_paths.is_empty());
        assert_eq!(updated.allowed_paths, vec!["src".to_string()]);
        assert_eq!(updated.config_hash, updated.compute_hash());
        let mut with_exclusion = updated.clone();
        with_exclusion.excluded_paths = vec!["generated".into()];
        assert_ne!(with_exclusion.compute_hash(), updated.config_hash);
        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn empty_scope_capabilities_and_license_policy_are_valid_and_hashed() {
        let (path, db, _candidate) = fixture().await;
        let omitted: NewProjectConfig = serde_json::from_value(serde_json::json!({
            "expectedRevision": 1,
            "active": true,
            "qualityProfile": {
                "requiredKinds": ["smoke"],
                "requiredTags": ["security"]
            },
            "licensePolicy": {
                "allowed": ["MIT", "LicenseRef-Custom"],
                "denied": ["BUSL-1.1"],
                "allowUnfree": true
            }
        }))
        .unwrap();
        assert!(omitted.allowed_paths.is_empty());
        assert!(omitted.capabilities.is_empty());
        let updated = db.update_project_config("project", &omitted).await.unwrap();
        assert_eq!(updated.allowed_paths, vec![".".to_string()]);
        assert!(updated.capabilities.is_empty());
        assert_eq!(updated.quality_profile.required_kinds, vec!["smoke"]);
        assert_eq!(updated.quality_profile.required_tags, vec!["security"]);
        assert_eq!(updated.license_policy.denied, vec!["BUSL-1.1"]);
        assert!(updated.license_policy.allow_unfree);
        assert_eq!(updated.config_hash, updated.compute_hash());

        let mut changed = updated.clone();
        changed.license_policy.allow_unfree = false;
        assert_ne!(changed.compute_hash(), updated.config_hash);

        let mut invalid = omitted.clone();
        invalid.expected_revision = updated.revision;
        invalid.capabilities = vec!["Write File".into()];
        assert!(matches!(
            db.update_project_config("project", &invalid).await,
            Err(Error::Validation(_))
        ));
        invalid.capabilities = Vec::new();
        invalid.license_policy.allowed = vec!["MIT OR Apache-2.0".into()];
        assert!(matches!(
            db.update_project_config("project", &invalid).await,
            Err(Error::Validation(_))
        ));
        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn action_spec_copies_project_excluded_paths() {
        let (path, db, _candidate) = fixture().await;
        let updated = db
            .update_project_config(
                "project",
                &NewProjectConfig {
                    expected_revision: 1,
                    allowed_paths: vec![".".into()],
                    excluded_paths: vec!["generated".into(), "*.snap".into()],
                    capabilities: vec!["repository-edit".to_string()],
                    quality_profile: QualityPolicy::default(),
                    license_policy: LicensePolicy::default(),
                    active: true,
                    dependencies: None,
                    environment: None,
                    documentation_baseline: Default::default(),
                    platforms: Vec::new(),
                    planning: Default::default(),
                },
            )
            .await
            .unwrap();
        let action = db
            .create_action_with_spec(
                "project",
                "Implement the feature.",
                "opencode",
                "deepseek-v4.1-flash",
                "excluded-paths-action",
                ActionSpecInput {
                    allowed_paths: &updated.allowed_paths,
                    checks: &[],
                    dependency_plan: None,
                },
            )
            .await
            .unwrap();
        assert_eq!(action.spec.allowed_paths, vec![".".to_string()]);
        assert_eq!(
            action.spec.excluded_paths,
            vec!["generated".to_string(), "*.snap".to_string()]
        );
        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn documentation_baseline_platforms_and_planning_policy_validate_and_persist() {
        let (path, db, _candidate) = fixture().await;
        let custom_baseline =
            crate::lead::DocumentationBaseline::Custom(crate::lead::DocumentationBaselineCustom {
                documents: vec![crate::lead::DocumentationBaselineDocument {
                    path: "docs/guide.md".into(),
                    purpose: "Guide".into(),
                }],
            });
        let planning = crate::planning::route::PlanningWorkflowPolicy {
            openspec_required: true,
            required_artifacts: vec![
                crate::planning::route::PlanningArtifactKind::OpenSpec,
                crate::planning::route::PlanningArtifactKind::DoD,
            ],
            required_reviewers: vec![crate::planning::ReviewerRole::Security],
            max_plan_repair_attempts: None,
        };
        let updated = db
            .update_project_config(
                "project",
                &NewProjectConfig {
                    expected_revision: 1,
                    allowed_paths: vec![".".into()],
                    excluded_paths: Vec::new(),
                    capabilities: Vec::new(),
                    quality_profile: QualityPolicy::default(),
                    license_policy: LicensePolicy::default(),
                    active: true,
                    dependencies: None,
                    environment: None,
                    documentation_baseline: custom_baseline.clone(),
                    platforms: vec!["x86_64-linux".into(), "aarch64-linux".into()],
                    planning: planning.clone(),
                },
            )
            .await
            .unwrap();
        assert_eq!(updated.documentation_baseline, custom_baseline);
        assert_eq!(
            updated.platforms,
            vec!["x86_64-linux".to_string(), "aarch64-linux".to_string()]
        );
        assert_eq!(updated.planning, planning);
        assert_eq!(
            db.project_config("project")
                .await
                .unwrap()
                .documentation_baseline,
            custom_baseline
        );

        let mut invalid = NewProjectConfig {
            expected_revision: updated.revision,
            allowed_paths: vec![".".into()],
            excluded_paths: Vec::new(),
            capabilities: Vec::new(),
            quality_profile: QualityPolicy::default(),
            license_policy: LicensePolicy::default(),
            active: true,
            dependencies: None,
            environment: None,
            documentation_baseline: crate::lead::DocumentationBaseline::Custom(
                crate::lead::DocumentationBaselineCustom {
                    documents: vec![crate::lead::DocumentationBaselineDocument {
                        path: "../outside.md".into(),
                        purpose: "unsafe".into(),
                    }],
                },
            ),
            platforms: Vec::new(),
            planning: Default::default(),
        };
        assert!(matches!(
            db.update_project_config("project", &invalid).await,
            Err(Error::Validation(_))
        ));
        invalid.documentation_baseline = crate::lead::DocumentationBaseline::default();
        invalid.platforms = vec!["not a nix system".into()];
        assert!(matches!(
            db.update_project_config("project", &invalid).await,
            Err(Error::Validation(_))
        ));
        invalid.platforms = Vec::new();
        invalid.planning = crate::planning::route::PlanningWorkflowPolicy {
            max_plan_repair_attempts: Some(0),
            ..Default::default()
        };
        assert!(matches!(
            db.update_project_config("project", &invalid).await,
            Err(Error::Validation(_))
        ));
        db.close().await;
        let _ = std::fs::remove_file(path);
    }
    #[tokio::test]
    async fn dynamic_tools_config_is_validated_hashed_and_round_trips() {
        use crate::lead::{
            DynamicToolsConfig, DynamicToolsLicensePolicy, ExplicitDynamicLicensePolicy,
            ProjectEnvironmentConfig,
        };
        let (path, db, _candidate) = fixture().await;
        let initial = db.project_config("project").await.unwrap();
        assert!(initial.environment.dynamic_tools.enabled);
        assert!(initial.environment.dynamic_tools.auto_install);
        assert_eq!(
            initial.environment.dynamic_tools.license_policy,
            DynamicToolsLicensePolicy::Project
        );
        assert_eq!(initial.environment.dynamic_tools.max_tool_installs, None);
        let disabled = db
            .update_project_config(
                "project",
                &NewProjectConfig {
                    expected_revision: initial.revision,
                    allowed_paths: initial.allowed_paths.clone(),
                    excluded_paths: initial.excluded_paths.clone(),
                    capabilities: initial.capabilities.clone(),
                    quality_profile: initial.quality_profile.clone(),
                    license_policy: initial.license_policy.clone(),
                    dependencies: None,
                    environment: Some(ProjectEnvironmentConfig {
                        dynamic_tools: DynamicToolsConfig {
                            enabled: false,
                            auto_install: false,
                            license_policy: DynamicToolsLicensePolicy::Explicit(
                                ExplicitDynamicLicensePolicy {
                                    allowed: vec!["MIT".into()],
                                    denied: vec!["BUSL-1.1".into()],
                                    allow_unfree: false,
                                },
                            ),
                            max_tool_installs: Some(2),
                        },
                    }),
                    documentation_baseline: Default::default(),
                    platforms: Vec::new(),
                    planning: Default::default(),
                    active: true,
                },
            )
            .await
            .unwrap();
        assert_eq!(disabled.revision, 2);
        assert_ne!(disabled.config_hash, initial.config_hash);
        assert_eq!(disabled.config_hash, disabled.compute_hash());
        assert!(!disabled.environment.dynamic_tools.enabled);
        assert_eq!(
            disabled.environment.dynamic_tools.max_tool_installs,
            Some(2)
        );
        let loaded = db.project_config("project").await.unwrap();
        assert_eq!(loaded.environment, disabled.environment);

        let mut invalid = NewProjectConfig {
            expected_revision: loaded.revision,
            allowed_paths: loaded.allowed_paths.clone(),
            excluded_paths: loaded.excluded_paths.clone(),
            capabilities: loaded.capabilities.clone(),
            quality_profile: loaded.quality_profile.clone(),
            license_policy: loaded.license_policy.clone(),
            dependencies: None,
            environment: Some(ProjectEnvironmentConfig {
                dynamic_tools: DynamicToolsConfig {
                    license_policy: DynamicToolsLicensePolicy::Explicit(
                        ExplicitDynamicLicensePolicy {
                            allowed: vec!["MIT OR Apache-2.0".into()],
                            denied: Vec::new(),
                            allow_unfree: false,
                        },
                    ),
                    ..Default::default()
                },
            }),
            documentation_baseline: Default::default(),
            platforms: Vec::new(),
            planning: Default::default(),
            active: true,
        };
        assert!(matches!(
            db.update_project_config("project", &invalid).await,
            Err(Error::Validation(_))
        ));
        invalid.environment = None;
        let preserved = db.update_project_config("project", &invalid).await.unwrap();
        assert_eq!(preserved.environment, loaded.environment);
        db.close().await;
        let _ = std::fs::remove_file(path);
    }
}
