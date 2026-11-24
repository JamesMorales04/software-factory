//! Parity tests for the read-only `gix` Git adapter.
//!
//! The oracle is a deliberately hardened Git CLI: no system or global config,
//! no terminal prompt, optional locks disabled and replacement objects
//! disabled. Fixture creation may use replacement refs; only the oracle reads
//! must ignore them.

use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicU64, Ordering},
};

use factory_native::git_adapter::{
    GitHeadRead, GitObjectId, GitReadError, GitReader, MAX_COMMIT_OBJECT_BYTES, MAX_PARENTS,
};

#[cfg(windows)]
const NULL_DEVICE: &str = "NUL";
#[cfg(not(windows))]
const NULL_DEVICE: &str = "/dev/null";

static DIRECTORY_COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let unique = DIRECTORY_COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "factory-git-adapter-{label}-{}-{unique}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create temporary directory");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct TempRepo(TempDir);

impl TempRepo {
    fn new() -> Self {
        let directory = TempDir::new("repo");
        setup_git(directory.path(), &["init", "-q", "-b", "main"]);
        Self(directory)
    }

    fn path(&self) -> &Path {
        self.0.path()
    }

    fn commit(&self, file: &str, content: &str, message: &str) {
        fs::write(self.path().join(file), content).expect("write fixture file");
        setup_git(self.path(), &["add", file]);
        setup_git(
            self.path(),
            &[
                "-c",
                "user.name=Factory Test",
                "-c",
                "user.email=test@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "-q",
                "-m",
                message,
            ],
        );
    }
}

fn git_command(path: &Path, args: &[&str], ignore_replacements: bool) -> Command {
    let mut command = Command::new("git");
    command
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("LC_ALL", "C")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_SYSTEM", NULL_DEVICE)
        .env("GIT_CONFIG_GLOBAL", NULL_DEVICE);
    if ignore_replacements {
        // Git 2.39 does not let GIT_NO_REPLACE_OBJECTS override a
        // repository-local core.useReplaceRefs=true, so the oracle also
        // passes an explicit command-line override.
        command.args(["-c", "core.useReplaceRefs=false"]);
        command.env("GIT_NO_REPLACE_OBJECTS", "1");
    }
    command.arg("-C").arg(path).args(args);
    command
}

fn run_git(path: &Path, args: &[&str], ignore_replacements: bool) -> std::process::Output {
    git_command(path, args, ignore_replacements)
        .output()
        .expect("run git")
}

fn setup_git(path: &Path, args: &[&str]) -> String {
    let output = run_git(path, args, false);
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

fn setup_git_input(path: &Path, args: &[&str], input: &[u8]) -> String {
    let mut child = git_command(path, args, false)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn git");
    child
        .stdin
        .take()
        .expect("git stdin")
        .write_all(input)
        .expect("write git stdin");
    let output = child.wait_with_output().expect("wait for git");
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

fn oracle_git(path: &Path, args: &[&str]) -> String {
    let output = run_git(path, args, true);
    assert!(
        output.status.success(),
        "hardened git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

fn oracle_git_optional(path: &Path, args: &[&str]) -> Option<String> {
    let output = run_git(path, args, true);
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn assert_head_matches_oracle(repo: &TempRepo) -> GitHeadRead {
    let reader = GitReader::open(repo.path()).expect("open repository");
    let head = reader.head().expect("read HEAD");
    let head_commit = oracle_git(repo.path(), &["rev-parse", "HEAD"]);
    let head_tree = oracle_git(repo.path(), &["rev-parse", "HEAD^{tree}"]);
    assert_eq!(head.commit.commit.as_str(), head_commit.as_str());
    assert_eq!(head.commit.tree.as_str(), head_tree.as_str());
    let head_line = oracle_git(repo.path(), &["rev-list", "--parents", "-n", "1", "HEAD"]);
    let expected_parents: Vec<&str> = head_line.split_whitespace().skip(1).collect();
    let actual_parents: Vec<&str> = head
        .commit
        .parents
        .iter()
        .map(GitObjectId::as_str)
        .collect();
    assert_eq!(actual_parents, expected_parents);
    assert_eq!(
        head.reference,
        oracle_git_optional(repo.path(), &["symbolic-ref", "-q", "HEAD"])
    );
    assert_eq!(
        reader
            .commit(&head.commit.commit)
            .expect("read HEAD commit by id"),
        head.commit
    );
    head
}

fn write_synthetic_commit(repo: &TempRepo, parents: &[String], message: &str) -> String {
    let tree = oracle_git(repo.path(), &["rev-parse", "HEAD^{tree}"]);
    let mut body = format!("tree {tree}\n");
    for parent in parents {
        body.push_str(&format!("parent {parent}\n"));
    }
    body.push_str("author Factory Test <test@example.invalid> 1700000000 +0000\n");
    body.push_str("committer Factory Test <test@example.invalid> 1700000000 +0000\n\n");
    body.push_str(message);
    setup_git_input(
        repo.path(),
        &["hash-object", "-t", "commit", "-w", "--stdin"],
        body.as_bytes(),
    )
}

#[test]
fn linear_head_and_commit_match_hardened_cli() {
    let repo = TempRepo::new();
    repo.commit("file.txt", "one\n", "one");
    repo.commit("file.txt", "two\n", "two");
    let head = assert_head_matches_oracle(&repo);
    assert_eq!(head.commit.parents.len(), 1);
    assert_eq!(head.reference.as_deref(), Some("refs/heads/main"));
}

#[test]
fn merge_parent_order_matches_hardened_cli() {
    let repo = TempRepo::new();
    repo.commit("base.txt", "base\n", "base");
    setup_git(repo.path(), &["checkout", "-q", "-b", "feature"]);
    repo.commit("feature.txt", "feature\n", "feature");
    setup_git(repo.path(), &["checkout", "-q", "main"]);
    repo.commit("main.txt", "main\n", "main");
    setup_git(
        repo.path(),
        &[
            "-c",
            "user.name=Factory Test",
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "merge",
            "--no-ff",
            "-q",
            "-m",
            "merge feature",
            "feature",
        ],
    );
    let head = assert_head_matches_oracle(&repo);
    assert_eq!(head.commit.parents.len(), 2);
    let first_parent = oracle_git(repo.path(), &["rev-parse", "HEAD^1"]);
    let second_parent = oracle_git(repo.path(), &["rev-parse", "HEAD^2"]);
    assert_eq!(head.commit.parents[0].as_str(), first_parent.as_str());
    assert_eq!(head.commit.parents[1].as_str(), second_parent.as_str());
}

#[test]
fn bare_repository_head_matches_hardened_cli() {
    let repo = TempRepo::new();
    repo.commit("file.txt", "one\n", "one");
    let bare = TempDir::new("bare");
    setup_git(
        repo.path(),
        &[
            "clone",
            "-q",
            "--bare",
            repo.path().to_str().expect("repo path"),
            bare.path().to_str().expect("bare path"),
        ],
    );
    let reader = GitReader::open(bare.path()).expect("open bare repository");
    assert!(reader.is_bare());
    let head = reader.head().expect("read bare HEAD");
    let expected = oracle_git(bare.path(), &["rev-parse", "HEAD"]);
    assert_eq!(head.commit.commit.as_str(), expected.as_str());
    assert_eq!(head.reference.as_deref(), Some("refs/heads/main"));
}

#[test]
fn linked_worktree_head_matches_hardened_cli() {
    let repo = TempRepo::new();
    repo.commit("file.txt", "one\n", "one");
    let root = TempDir::new("linked-worktree");
    let worktree = root.path().join("wt");
    setup_git(
        repo.path(),
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "linked",
            worktree.to_str().expect("worktree path"),
        ],
    );
    let reader = GitReader::open(&worktree).expect("open linked worktree");
    let head = reader.head().expect("read linked HEAD");
    let expected = oracle_git(&worktree, &["rev-parse", "HEAD"]);
    assert_eq!(head.commit.commit.as_str(), expected.as_str());
    assert_eq!(head.reference.as_deref(), Some("refs/heads/linked"));
}

#[test]
fn roots_and_ref_resolution_match_hardened_cli() {
    let repo = TempRepo::new();
    repo.commit("file.txt", "one\n", "one");
    repo.commit("file.txt", "two\n", "two");
    let reader = GitReader::open(repo.path()).expect("open repository");
    assert!(!reader.is_bare());
    let roots: Vec<String> = reader
        .root_commits()
        .expect("root commits")
        .iter()
        .map(ToString::to_string)
        .collect();
    let expected: Vec<String> = oracle_git(repo.path(), &["rev-list", "--max-parents=0", "HEAD"])
        .split_whitespace()
        .map(str::to_owned)
        .collect();
    assert_eq!(roots, expected);

    let main = reader.resolve_ref_commit("main").expect("resolve main");
    let expected_main = oracle_git(repo.path(), &["rev-parse", "main^{commit}"]);
    assert_eq!(main.as_str(), expected_main.as_str());
    setup_git(repo.path(), &["tag", "v1"]);
    let tag = reader.resolve_ref_commit("v1").expect("resolve tag");
    let expected_tag = oracle_git(repo.path(), &["rev-parse", "v1^{commit}"]);
    assert_eq!(tag.as_str(), expected_tag.as_str());
    assert!(reader.resolve_ref_commit("HEAD^").is_err());
}

#[test]
fn shallow_repository_roots_match_hardened_cli() {
    let repo = TempRepo::new();
    repo.commit("file.txt", "one\n", "one");
    repo.commit("file.txt", "two\n", "two");
    repo.commit("file.txt", "three\n", "three");
    let shallow = TempDir::new("shallow");
    let source = format!("file://{}", repo.path().display());
    setup_git(
        repo.path(),
        &[
            "clone",
            "-q",
            "--depth=1",
            &source,
            shallow.path().to_str().expect("shallow path"),
        ],
    );
    let reader = GitReader::open(shallow.path()).expect("open shallow repository");
    let roots: Vec<String> = reader
        .root_commits()
        .expect("shallow root commits")
        .iter()
        .map(ToString::to_string)
        .collect();
    let expected: Vec<String> =
        oracle_git(shallow.path(), &["rev-list", "--max-parents=0", "HEAD"])
            .split_whitespace()
            .map(str::to_owned)
            .collect();
    assert_eq!(roots, expected);
    assert_eq!(roots.len(), 1);
}

#[test]
fn detached_head_has_no_reference() {
    let repo = TempRepo::new();
    repo.commit("file.txt", "one\n", "one");
    setup_git(repo.path(), &["checkout", "-q", "--detach", "HEAD"]);
    let head = assert_head_matches_oracle(&repo);
    assert!(head.reference.is_none());
}

#[test]
fn unborn_head_is_rejected() {
    let repo = TempRepo::new();
    let reader = GitReader::open(repo.path()).expect("open empty repository");
    assert_eq!(reader.head(), Err(GitReadError::UnbornHead));
}

#[test]
fn non_repository_is_rejected() {
    let directory = TempDir::new("not-a-repository");
    match GitReader::open(directory.path()) {
        Err(GitReadError::Open(_)) => {}
        other => panic!("expected Open error, got {other:?}"),
    }
}

#[test]
fn invalid_ids_missing_objects_and_non_commits_are_rejected() {
    let repo = TempRepo::new();
    repo.commit("file.txt", "one\n", "one");
    let reader = GitReader::open(repo.path()).expect("open repository");

    let invalid_hex = "g".repeat(40);
    for invalid in ["HEAD", "abc", invalid_hex.as_str()] {
        assert_eq!(
            GitObjectId::parse(invalid),
            Err(GitReadError::InvalidObjectId(invalid.to_owned()))
        );
    }

    let missing = GitObjectId::parse(&"0".repeat(40)).expect("shape-valid id");
    assert_eq!(
        reader.commit(&missing),
        Err(GitReadError::ObjectNotFound(missing.to_string()))
    );

    let wrong_hash = GitObjectId::parse(&"a".repeat(64)).expect("SHA-256 shape");
    assert_eq!(
        reader.commit(&wrong_hash),
        Err(GitReadError::HashLengthMismatch {
            expected: 40,
            actual: 64,
        })
    );

    let tree = GitObjectId::parse(&oracle_git(repo.path(), &["rev-parse", "HEAD^{tree}"]))
        .expect("tree id");
    assert_eq!(
        reader.commit(&tree),
        Err(GitReadError::NotACommit {
            id: tree.to_string()
        })
    );
}

#[test]
fn excessive_parents_are_rejected() {
    let repo = TempRepo::new();
    repo.commit("file.txt", "one\n", "one");
    let parent = oracle_git(repo.path(), &["rev-parse", "HEAD"]);
    let parents = vec![parent; MAX_PARENTS + 1];
    let synthetic = write_synthetic_commit(&repo, &parents, "too many parents\n");
    let id = GitObjectId::parse(&synthetic).expect("synthetic commit id");
    let reader = GitReader::open(repo.path()).expect("open repository");
    assert_eq!(
        reader.commit(&id),
        Err(GitReadError::TooManyParents {
            id: id.to_string(),
            max: MAX_PARENTS,
        })
    );
}

#[test]
fn oversized_commit_objects_are_rejected() {
    let repo = TempRepo::new();
    repo.commit("file.txt", "one\n", "one");
    let parent = oracle_git(repo.path(), &["rev-parse", "HEAD"]);
    let message = "x".repeat(MAX_COMMIT_OBJECT_BYTES + 1);
    let synthetic = write_synthetic_commit(&repo, &[parent], &message);
    let id = GitObjectId::parse(&synthetic).expect("synthetic commit id");
    let reader = GitReader::open(repo.path()).expect("open repository");
    assert_eq!(
        reader.commit(&id),
        Err(GitReadError::CommitTooLarge {
            id: id.to_string(),
            max: MAX_COMMIT_OBJECT_BYTES,
        })
    );
}

#[test]
fn replacement_refs_do_not_change_reads() {
    let repo = TempRepo::new();
    repo.commit("file.txt", "one\n", "one");
    let first = oracle_git(repo.path(), &["rev-parse", "HEAD"]);
    let first_tree = oracle_git(repo.path(), &["rev-parse", "HEAD^{tree}"]);
    repo.commit("file.txt", "two\n", "two");
    let second = oracle_git(repo.path(), &["rev-parse", "HEAD"]);
    let second_tree = oracle_git(repo.path(), &["rev-parse", "HEAD^{tree}"]);
    assert_ne!(first_tree, second_tree);

    setup_git(repo.path(), &["replace", first.as_str(), second.as_str()]);
    setup_git(repo.path(), &["config", "core.useReplaceRefs", "true"]);

    let reader = GitReader::open(repo.path()).expect("open repository");
    let first_id = GitObjectId::parse(&first).expect("first commit id");
    let commit = reader.commit(&first_id).expect("read replaced commit");
    assert_eq!(commit.tree.as_str(), first_tree.as_str());
    let first_tree_expression = format!("{first}^{{tree}}");
    let oracle_tree = oracle_git(repo.path(), &["rev-parse", first_tree_expression.as_str()]);
    assert_eq!(commit.tree.as_str(), oracle_tree.as_str());
    assert_ne!(commit.tree.as_str(), second_tree.as_str());
}
