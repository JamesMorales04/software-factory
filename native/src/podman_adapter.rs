//! Podman engine endpoint discovery and validation.
//!
//! The dedicated nested engine is reached only through a local Unix socket
//! owned by the current user. The broker remains the typed execution API; this
//! module does not expose the engine socket or accept operator-supplied
//! arbitrary Podman flags. Discovery is automatic: the private Compose runtime
//! may provide `CONTAINER_HOST`, otherwise a rootless runtime socket is
//! derived. Docker hosts, TCP/SSH endpoints and the rootful
//! `/run/podman/podman.sock` outside container mode are refused.
//!
//! The endpoint is a transport detail, not an isolation boundary. A container
//! is not certified isolation.

use std::{
    future::Future,
    path::{Component, Path, PathBuf},
    pin::Pin,
    time::Duration,
};

use bytes::Bytes;
use http_body_util::{BodyExt, Empty, Limited};
use hyper::{Method, Request, header};
use hyper_util::{client::legacy::Client, rt::TokioExecutor};
use hyperlocal::{UnixConnector, Uri as UnixUri};

/// Private engine socket used inside the Compose runtime container.
pub const CONTAINER_SOCKET: &str = "/run/podman/podman.sock";
/// API version configured on the typed client. Bollard carries it as a client
/// setting rather than a Unix-socket request prefix; the fake-socket tests
/// assert the exact resource route so an unexpected 404 cannot be mistaken for
/// absence by construction of the client.
pub fn api_version() -> bollard::ClientVersion {
    *bollard::API_DEFAULT_VERSION
}
/// Bound for every typed engine call, including inspect body reads.
const API_TIMEOUT: Duration = Duration::from_secs(10);
/// Bound for the narrow libpod info response body.
const MAX_INFO_BYTES: usize = 1024 * 1024;
/// Rootful host socket that must never be selected outside container mode.
pub const ROOTFUL_SOCKET: &str = "/run/podman/podman.sock";
const DOCKER_SOCKET: &str = "/var/run/docker.sock";
const DOCKER_SOCKET_ALT: &str = "/run/docker.sock";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveryEnv {
    pub container_mode: bool,
    pub container_host: Option<String>,
    pub docker_host: Option<String>,
    pub xdg_runtime_dir: Option<PathBuf>,
    pub uid: u32,
}

impl DiscoveryEnv {
    /// Read discovery inputs from the process environment.
    #[cfg(unix)]
    pub fn from_process() -> Result<Self, PodmanDiscoveryError> {
        let container_mode = std::env::var("FACTORY_CONTAINER_MODE").as_deref() == Ok("1");
        let container_host = std::env::var("CONTAINER_HOST").ok();
        let docker_host = std::env::var("DOCKER_HOST").ok();
        let xdg_runtime_dir = std::env::var_os("XDG_RUNTIME_DIR")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from);
        // geteuid is a side-effect-free syscall; no pointer or memory is
        // involved. It is the only reliable way to bind ownership checks to the
        // effective user.
        let uid = unsafe { libc::geteuid() };
        Ok(Self {
            container_mode,
            container_host,
            docker_host,
            xdg_runtime_dir,
            uid,
        })
    }

    /// Windows Podman discovery is not implemented or tested.
    #[cfg(not(unix))]
    pub fn from_process() -> Result<Self, PodmanDiscoveryError> {
        Err(PodmanDiscoveryError::UnsupportedPlatform)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineEndpoint {
    socket: PathBuf,
}

impl EngineEndpoint {
    pub fn socket(&self) -> &Path {
        &self.socket
    }
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum PodmanDiscoveryError {
    #[error("Docker host endpoints are not used by the dedicated Podman engine")]
    DockerHostRejected,
    #[error("Podman endpoint is not an allowed Unix endpoint")]
    UnsupportedEndpoint,
    #[error("Podman endpoint path is invalid")]
    InvalidPath,
    #[error("Podman endpoint is outside the approved rootless/private roots: {0}")]
    OutsideApprovedRoot(String),
    #[error("Podman endpoint is the Docker host socket: {0}")]
    DockerSocket(String),
    #[error("Podman endpoint is unavailable: {0}")]
    Unavailable(String),
    #[error("Podman endpoint is a symlink: {0}")]
    Symlink(String),
    #[error("Podman endpoint is not a Unix socket: {0}")]
    NotSocket(String),
    #[error("Podman endpoint permissions are not private: {0}")]
    InsecureMode(String),
    #[error("Podman endpoint is not owned by the current user: {0}")]
    ForeignOwner(String),
    #[error("Podman API request failed: {0}")]
    Api(String),
    #[error("Podman resource reference is invalid: {0}")]
    InvalidResource(String),
    #[error("Podman discovery is not supported on this platform")]
    UnsupportedPlatform,
}

/// Boxed future returned by [`EngineApi`] so the broker can hold a typed engine
/// behind a trait object without exposing the concrete transport.
pub type EngineFuture<'a, T> =
    Pin<Box<dyn Future<Output = Result<T, PodmanDiscoveryError>> + Send + 'a>>;

/// Narrow typed engine operations the broker may call. The broker keeps all
/// resource ownership and policy decisions; this trait only carries transport
/// calls, and every method is intentionally explicit rather than accepting
/// arbitrary Podman arguments.
pub trait EngineApi: Send + Sync {
    fn version(&self) -> EngineFuture<'_, serde_json::Value>;
    fn info(&self) -> EngineFuture<'_, serde_json::Value>;
    fn volume_exists<'a>(&'a self, name: &'a str) -> EngineFuture<'a, bool>;
    fn container_exists<'a>(&'a self, name: &'a str) -> EngineFuture<'a, bool>;
    fn image_exists<'a>(&'a self, image: &'a str) -> EngineFuture<'a, bool>;
}

/// Typed client for the private engine API. The broker still owns the typed
/// resource policy; this client only performs the transport calls.
pub struct PodmanEngine {
    docker: bollard::Docker,
    socket: PathBuf,
}

impl PodmanEngine {
    #[cfg(unix)]
    pub fn connect(endpoint: &EngineEndpoint) -> Result<Self, PodmanDiscoveryError> {
        let path = endpoint
            .socket()
            .to_str()
            .ok_or(PodmanDiscoveryError::InvalidPath)?;
        let socket = endpoint.socket().to_path_buf();
        let docker = bollard::Docker::connect_with_unix(path, 20, bollard::API_DEFAULT_VERSION)
            .map_err(|error| PodmanDiscoveryError::Api(error.to_string()))?;
        Ok(Self { docker, socket })
    }

    #[cfg(not(unix))]
    pub fn connect(_endpoint: &EngineEndpoint) -> Result<Self, PodmanDiscoveryError> {
        Err(PodmanDiscoveryError::UnsupportedPlatform)
    }

    pub async fn version(&self) -> Result<serde_json::Value, PodmanDiscoveryError> {
        let version = tokio::time::timeout(API_TIMEOUT, self.docker.version())
            .await
            .map_err(|_| PodmanDiscoveryError::Api("version request timed out".into()))?
            .map_err(|error| PodmanDiscoveryError::Api(error.to_string()))?;
        serde_json::to_value(version).map_err(|error| PodmanDiscoveryError::Api(error.to_string()))
    }

    /// Read the native libpod info document, not the Docker-compatible one.
    ///
    /// The Docker-compatible `/info` response carries `Rootless` as a top-level
    /// field that bollard's typed `SystemInfo` does not model, so the broker
    /// cannot reliably decide rootful-in-rootless from it. `libpod/info` keeps
    /// `host.security.rootless`, which is the documented shape the preflight
    /// already checks. The path is fixed to the server-reported API version and
    /// never accepts caller input.
    pub async fn info(&self) -> Result<serde_json::Value, PodmanDiscoveryError> {
        let version = tokio::time::timeout(API_TIMEOUT, self.docker.version())
            .await
            .map_err(|_| PodmanDiscoveryError::Api("info version request timed out".into()))?
            .map_err(|error| PodmanDiscoveryError::Api(error.to_string()))?;
        let api_version = version
            .api_version
            .as_deref()
            .filter(|value| valid_api_version(value))
            .ok_or_else(|| {
                PodmanDiscoveryError::Api(
                    "podman did not report a safe API version for libpod info".into(),
                )
            })?;
        let uri: hyper::Uri =
            UnixUri::new(&self.socket, &format!("/v{api_version}/libpod/info")).into();
        let request = Request::builder()
            .method(Method::GET)
            .uri(uri)
            .header(header::ACCEPT, "application/json")
            .body(Empty::<Bytes>::new())
            .map_err(|error| PodmanDiscoveryError::Api(error.to_string()))?;
        let client: Client<UnixConnector, Empty<Bytes>> =
            Client::builder(TokioExecutor::new()).build(UnixConnector);
        tokio::time::timeout(API_TIMEOUT, async {
            let response = client
                .request(request)
                .await
                .map_err(|error| PodmanDiscoveryError::Api(error.to_string()))?;
            if !response.status().is_success() {
                return Err(PodmanDiscoveryError::Api(format!(
                    "libpod info returned {}",
                    response.status()
                )));
            }
            let body = Limited::new(response.into_body(), MAX_INFO_BYTES)
                .collect()
                .await
                .map_err(|error| {
                    PodmanDiscoveryError::Api(format!("libpod info body failed: {error}"))
                })?
                .to_bytes();
            serde_json::from_slice(&body)
                .map_err(|error| PodmanDiscoveryError::Api(format!("libpod info JSON: {error}")))
        })
        .await
        .map_err(|_| PodmanDiscoveryError::Api("libpod info timed out".into()))?
    }

    pub async fn volume_exists(&self, name: &str) -> Result<bool, PodmanDiscoveryError> {
        let result = tokio::time::timeout(API_TIMEOUT, self.docker.inspect_volume(name))
            .await
            .map_err(|_| PodmanDiscoveryError::Api("volume inspect timed out".into()))?;
        match result {
            Ok(_) => Ok(true),
            Err(bollard::errors::Error::DockerResponseServerError {
                status_code: 404, ..
            }) => Ok(false),
            Err(error) => Err(PodmanDiscoveryError::Api(error.to_string())),
        }
    }

    pub async fn container_exists(&self, name: &str) -> Result<bool, PodmanDiscoveryError> {
        let result = tokio::time::timeout(API_TIMEOUT, self.docker.inspect_container(name, None))
            .await
            .map_err(|_| PodmanDiscoveryError::Api("container inspect timed out".into()))?;
        match result {
            Ok(_) => Ok(true),
            Err(bollard::errors::Error::DockerResponseServerError {
                status_code: 404, ..
            }) => Ok(false),
            Err(error) => Err(PodmanDiscoveryError::Api(error.to_string())),
        }
    }

    pub async fn image_exists(&self, image: &str) -> Result<bool, PodmanDiscoveryError> {
        validate_image_reference(image)?;
        let result = tokio::time::timeout(API_TIMEOUT, self.docker.inspect_image(image))
            .await
            .map_err(|_| PodmanDiscoveryError::Api("image inspect timed out".into()))?;
        match result {
            Ok(_) => Ok(true),
            Err(bollard::errors::Error::DockerResponseServerError {
                status_code: 404, ..
            }) => Ok(false),
            Err(error) => Err(PodmanDiscoveryError::Api(error.to_string())),
        }
    }
}

impl EngineApi for PodmanEngine {
    fn version(&self) -> EngineFuture<'_, serde_json::Value> {
        Box::pin(PodmanEngine::version(self))
    }

    fn info(&self) -> EngineFuture<'_, serde_json::Value> {
        Box::pin(PodmanEngine::info(self))
    }

    fn volume_exists<'a>(&'a self, name: &'a str) -> EngineFuture<'a, bool> {
        Box::pin(PodmanEngine::volume_exists(self, name))
    }

    fn container_exists<'a>(&'a self, name: &'a str) -> EngineFuture<'a, bool> {
        Box::pin(PodmanEngine::container_exists(self, name))
    }

    fn image_exists<'a>(&'a self, image: &'a str) -> EngineFuture<'a, bool> {
        Box::pin(PodmanEngine::image_exists(self, image))
    }
}

/// Accept only a bounded `major.minor` reported by the server before using the
/// value in a fixed libpod path. Each part is limited to four digits and parsed
/// as `u16`; the major component must stay in the Docker API's single-digit
/// range.
fn valid_api_version(value: &str) -> bool {
    let mut parts = value.split('.');
    let (Some(major), Some(minor)) = (
        parse_api_version_part(parts.next()),
        parse_api_version_part(parts.next()),
    ) else {
        return false;
    };
    parts.next().is_none() && (1..=9).contains(&major) && minor <= 999
}

fn parse_api_version_part(part: Option<&str>) -> Option<u16> {
    let part = part?;
    if part.is_empty() || part.len() > 4 || !part.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    part.parse().ok()
}

/// Image references are interpolated into the inspect path by the client;
/// reject anything outside the Docker reference alphabet so a reference cannot
/// inject path segments, query parameters or fragments.
fn validate_image_reference(image: &str) -> Result<(), PodmanDiscoveryError> {
    let valid = !image.is_empty()
        && image.len() <= 512
        && !image.starts_with('/')
        && !image
            .split('/')
            .any(|segment| segment.is_empty() || segment == "." || segment == "..")
        && image.chars().all(|character| {
            character.is_ascii_alphanumeric()
                || matches!(character, '.' | '_' | '-' | '/' | ':' | '@')
        });
    if valid {
        Ok(())
    } else {
        Err(PodmanDiscoveryError::InvalidResource(image.to_owned()))
    }
}

/// Resolve and validate the engine endpoint. No fallback to Docker, TCP, SSH,
/// a host socket or a rootful endpoint is attempted.
pub fn discover(env: &DiscoveryEnv) -> Result<EngineEndpoint, PodmanDiscoveryError> {
    let path = resolve_endpoint(env)?;
    validate_socket(&path, env)?;
    Ok(EngineEndpoint { socket: path })
}

/// Resolve the endpoint path without touching the filesystem. Exposed for
/// deterministic path-policy tests and broker preflight diagnostics.
pub fn resolve_endpoint(env: &DiscoveryEnv) -> Result<PathBuf, PodmanDiscoveryError> {
    if env.docker_host.is_some() {
        return Err(PodmanDiscoveryError::DockerHostRejected);
    }
    let path = match env.container_host.as_deref() {
        Some(value) => parse_unix_endpoint(value)?,
        None => default_endpoint(env)?,
    };
    ensure_approved_root(&path, env)?;
    Ok(path)
}

fn parse_unix_endpoint(value: &str) -> Result<PathBuf, PodmanDiscoveryError> {
    let value = value.trim();
    if value.is_empty() {
        return Err(PodmanDiscoveryError::UnsupportedEndpoint);
    }
    let path = value
        .strip_prefix("unix://")
        .ok_or(PodmanDiscoveryError::UnsupportedEndpoint)?;
    let path = PathBuf::from(path);
    if !path.is_absolute() {
        return Err(PodmanDiscoveryError::InvalidPath);
    }
    reject_unsafe_components(&path)?;
    reject_docker_socket(&path)?;
    reject_symlink_ancestors(&path)?;
    Ok(path)
}

fn default_endpoint(env: &DiscoveryEnv) -> Result<PathBuf, PodmanDiscoveryError> {
    if env.container_mode {
        return Ok(PathBuf::from(CONTAINER_SOCKET));
    }
    let root = match env.xdg_runtime_dir.as_ref() {
        Some(root) if root.is_absolute() => {
            reject_unsafe_components(root)?;
            reject_symlink_ancestors(root)?;
            root.clone()
        }
        Some(_) => {
            return Err(PodmanDiscoveryError::InvalidPath);
        }
        None => PathBuf::from(format!("/run/user/{}", env.uid)),
    };
    let path = root.join("podman/podman.sock");
    reject_unsafe_components(&path)?;
    reject_symlink_ancestors(&path)?;
    Ok(path)
}

fn ensure_approved_root(path: &Path, env: &DiscoveryEnv) -> Result<(), PodmanDiscoveryError> {
    if env.container_mode {
        if path == Path::new(CONTAINER_SOCKET) {
            return Ok(());
        }
        return Err(PodmanDiscoveryError::OutsideApprovedRoot(
            path.display().to_string(),
        ));
    }
    if path == Path::new(ROOTFUL_SOCKET) {
        return Err(PodmanDiscoveryError::OutsideApprovedRoot(
            path.display().to_string(),
        ));
    }
    let user_root = PathBuf::from(format!("/run/user/{}/podman", env.uid));
    let xdg_root = env
        .xdg_runtime_dir
        .as_ref()
        .filter(|root| root.is_absolute())
        .map(|root| root.join("podman"));
    if path.starts_with(&user_root) || xdg_root.is_some_and(|root| path.starts_with(root)) {
        Ok(())
    } else {
        Err(PodmanDiscoveryError::OutsideApprovedRoot(
            path.display().to_string(),
        ))
    }
}

fn reject_unsafe_components(path: &Path) -> Result<(), PodmanDiscoveryError> {
    if path
        .components()
        .any(|part| matches!(part, Component::CurDir | Component::ParentDir))
    {
        return Err(PodmanDiscoveryError::InvalidPath);
    }
    Ok(())
}

fn reject_symlink_ancestors(path: &Path) -> Result<(), PodmanDiscoveryError> {
    let mut current = PathBuf::new();
    for component in path.components() {
        current.push(component.as_os_str());
        if let Ok(metadata) = std::fs::symlink_metadata(&current)
            && metadata.file_type().is_symlink()
        {
            return Err(PodmanDiscoveryError::Symlink(current.display().to_string()));
        }
    }
    Ok(())
}

fn reject_docker_socket(path: &Path) -> Result<(), PodmanDiscoveryError> {
    if path == Path::new(DOCKER_SOCKET) || path == Path::new(DOCKER_SOCKET_ALT) {
        return Err(PodmanDiscoveryError::DockerSocket(
            path.display().to_string(),
        ));
    }
    Ok(())
}

#[cfg(unix)]
fn validate_socket(path: &Path, env: &DiscoveryEnv) -> Result<(), PodmanDiscoveryError> {
    use std::os::unix::fs::{FileTypeExt, MetadataExt};

    let metadata = std::fs::symlink_metadata(path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            PodmanDiscoveryError::Unavailable(path.display().to_string())
        } else {
            PodmanDiscoveryError::Unavailable(format!("{}: {error}", path.display()))
        }
    })?;
    if metadata.file_type().is_symlink() {
        return Err(PodmanDiscoveryError::Symlink(path.display().to_string()));
    }
    if !metadata.file_type().is_socket() {
        return Err(PodmanDiscoveryError::NotSocket(path.display().to_string()));
    }
    if metadata.mode() & 0o077 != 0 {
        return Err(PodmanDiscoveryError::InsecureMode(
            path.display().to_string(),
        ));
    }
    if metadata.uid() != env.uid {
        return Err(PodmanDiscoveryError::ForeignOwner(
            path.display().to_string(),
        ));
    }
    let parent = path.parent().ok_or(PodmanDiscoveryError::InvalidPath)?;
    let parent_metadata = std::fs::symlink_metadata(parent).map_err(|error| {
        PodmanDiscoveryError::Unavailable(format!("{}: {error}", parent.display()))
    })?;
    if !parent_metadata.is_dir() {
        return Err(PodmanDiscoveryError::InvalidPath);
    }
    if parent_metadata.mode() & 0o077 != 0 {
        return Err(PodmanDiscoveryError::InsecureMode(
            parent.display().to_string(),
        ));
    }
    if parent_metadata.uid() != env.uid {
        return Err(PodmanDiscoveryError::ForeignOwner(
            parent.display().to_string(),
        ));
    }
    Ok(())
}

#[cfg(not(unix))]
fn validate_socket(_path: &Path, _env: &DiscoveryEnv) -> Result<(), PodmanDiscoveryError> {
    Err(PodmanDiscoveryError::UnsupportedPlatform)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::{
        fs,
        os::unix::{fs::PermissionsExt, net::UnixListener},
        sync::atomic::{AtomicU64, Ordering},
    };

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TempSocket {
        root: PathBuf,
        socket: PathBuf,
        _listener: UnixListener,
    }

    impl TempSocket {
        fn new() -> Self {
            let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
            let root = std::env::temp_dir().join(format!(
                "factory-podman-discovery-{}-{unique}",
                std::process::id()
            ));
            let podman = root.join("podman");
            fs::create_dir_all(&podman).unwrap();
            fs::set_permissions(&podman, fs::Permissions::from_mode(0o700)).unwrap();
            let socket = podman.join("podman.sock");
            let listener = UnixListener::bind(&socket).unwrap();
            fs::set_permissions(&socket, fs::Permissions::from_mode(0o700)).unwrap();
            Self {
                root,
                socket,
                _listener: listener,
            }
        }
    }

    impl Drop for TempSocket {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    fn env(xdg: &Path) -> DiscoveryEnv {
        DiscoveryEnv {
            container_mode: false,
            container_host: None,
            docker_host: None,
            xdg_runtime_dir: Some(xdg.to_path_buf()),
            uid: unsafe { libc::geteuid() },
        }
    }

    #[test]
    fn discovers_an_owned_rootless_socket() {
        let temp = TempSocket::new();
        let input = env(&temp.root);
        let endpoint = discover(&input).unwrap();
        assert_eq!(endpoint.socket(), temp.socket);
    }

    #[test]
    fn accepts_only_approved_unix_endpoints() {
        let temp = TempSocket::new();
        let mut input = env(&temp.root);
        input.container_host = Some(format!("unix://{}", temp.socket.display()));
        assert_eq!(discover(&input).unwrap().socket(), temp.socket);

        for invalid in [
            "tcp://127.0.0.1:2375",
            "ssh://host/socket",
            "unix://relative",
        ] {
            input.container_host = Some(invalid.into());
            assert!(matches!(
                resolve_endpoint(&input),
                Err(PodmanDiscoveryError::UnsupportedEndpoint | PodmanDiscoveryError::InvalidPath)
            ));
        }

        input.container_host = Some(format!("unix://{ROOTFUL_SOCKET}"));
        assert!(matches!(
            resolve_endpoint(&input),
            Err(PodmanDiscoveryError::OutsideApprovedRoot(_))
        ));

        input.container_host = None;
        input.container_mode = true;
        assert_eq!(
            resolve_endpoint(&input).unwrap(),
            Path::new(CONTAINER_SOCKET)
        );
    }

    #[test]
    fn rejects_traversal_relative_paths_and_foreign_owners() {
        let temp = TempSocket::new();
        let mut input = env(Path::new("/run/podman/.."));
        assert!(matches!(
            resolve_endpoint(&input),
            Err(PodmanDiscoveryError::InvalidPath)
        ));

        input = env(&temp.root);
        input.xdg_runtime_dir = Some(PathBuf::from("relative"));
        assert!(matches!(
            resolve_endpoint(&input),
            Err(PodmanDiscoveryError::InvalidPath)
        ));

        input = env(&temp.root);
        input.container_mode = true;
        input.container_host = Some(format!("unix://{}", temp.socket.display()));
        assert!(matches!(
            resolve_endpoint(&input),
            Err(PodmanDiscoveryError::OutsideApprovedRoot(_))
        ));

        input = env(&temp.root);
        input.uid = if input.uid == u32::MAX {
            input.uid - 1
        } else {
            input.uid + 1
        };
        assert!(matches!(
            discover(&input),
            Err(PodmanDiscoveryError::ForeignOwner(_))
        ));

        input = env(&temp.root);
        input.container_host = Some(format!("unix://{DOCKER_SOCKET_ALT}"));
        assert!(matches!(
            resolve_endpoint(&input),
            Err(PodmanDiscoveryError::DockerSocket(_))
        ));
    }

    #[test]
    fn rejects_insecure_socket_mode() {
        let temp = TempSocket::new();
        fs::set_permissions(&temp.socket, fs::Permissions::from_mode(0o755)).unwrap();
        let input = env(&temp.root);
        assert!(matches!(
            discover(&input),
            Err(PodmanDiscoveryError::InsecureMode(_))
        ));
    }

    #[test]
    fn rejects_docker_hosts_and_docker_sockets() {
        let temp = TempSocket::new();
        let mut input = env(&temp.root);
        input.docker_host = Some(format!("unix://{}", temp.socket.display()));
        assert_eq!(
            resolve_endpoint(&input),
            Err(PodmanDiscoveryError::DockerHostRejected)
        );
        input.docker_host = None;
        input.container_host = Some(format!("unix://{DOCKER_SOCKET}"));
        assert!(matches!(
            resolve_endpoint(&input),
            Err(PodmanDiscoveryError::DockerSocket(_))
        ));
    }

    #[test]
    fn rejects_symlinked_xdg_ancestor() {
        let temp = TempSocket::new();
        let link = temp.root.join("xdg-link");
        std::os::unix::fs::symlink(&temp.root, &link).unwrap();
        let input = env(&link);
        assert!(matches!(
            discover(&input),
            Err(PodmanDiscoveryError::Symlink(_))
        ));
    }

    #[tokio::test]
    async fn malformed_private_api_response_is_a_typed_error() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "factory-podman-api-{}-{unique}",
            std::process::id()
        ));
        let podman = root.join("podman");
        fs::create_dir_all(&podman).unwrap();
        fs::set_permissions(&podman, fs::Permissions::from_mode(0o700)).unwrap();
        let socket = podman.join("podman.sock");
        let listener = tokio::net::UnixListener::bind(&socket).unwrap();
        fs::set_permissions(&socket, fs::Permissions::from_mode(0o700)).unwrap();
        let task = tokio::spawn(async move {
            if let Ok((mut stream, _)) = listener.accept().await {
                let mut buffer = [0u8; 4096];
                let _ = stream.read(&mut buffer).await;
                let _ = stream
                    .write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 8\r\n\r\nnot-json",
                    )
                    .await;
            }
        });

        let input = env(&root);
        let endpoint = discover(&input).unwrap();
        let engine = PodmanEngine::connect(&endpoint).unwrap();
        assert!(matches!(
            engine.version().await,
            Err(PodmanDiscoveryError::Api(_))
        ));

        task.abort();
        let _ = fs::remove_dir_all(root);
    }

    fn api_root(label: &str) -> (PathBuf, PathBuf) {
        let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "factory-podman-fake-api-{label}-{}-{unique}",
            std::process::id()
        ));
        let podman = root.join("podman");
        fs::create_dir_all(&podman).unwrap();
        fs::set_permissions(&podman, fs::Permissions::from_mode(0o700)).unwrap();
        (root, podman.join("podman.sock"))
    }

    /// Minimal deterministic HTTP/1.1 server on a private Unix socket. It
    /// records each request line and replies with the next canned response in
    /// order, so typed-client request shape (method, path and query) can be
    /// asserted without an engine or network.
    async fn serve_api(
        listener: tokio::net::UnixListener,
        responses: Vec<(u16, Vec<u8>)>,
    ) -> tokio::task::JoinHandle<Vec<String>> {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        tokio::spawn(async move {
            let mut seen = Vec::new();
            for response in &responses {
                let Ok(Ok((mut stream, _))) =
                    tokio::time::timeout(Duration::from_secs(5), listener.accept()).await
                else {
                    break;
                };
                let mut buffer = Vec::new();
                let mut chunk = [0u8; 1024];
                while !buffer.windows(4).any(|window| window == b"\r\n\r\n") {
                    match tokio::time::timeout(Duration::from_secs(5), stream.read(&mut chunk))
                        .await
                    {
                        Ok(Ok(0)) | Ok(Err(_)) | Err(_) => break,
                        Ok(Ok(read)) => buffer.extend_from_slice(&chunk[..read]),
                    }
                }
                let request = String::from_utf8_lossy(&buffer);
                let line = request.lines().next().unwrap_or_default().to_owned();
                seen.push(line);
                let reason = match response.0 {
                    200 => "OK",
                    204 => "No Content",
                    404 => "Not Found",
                    _ => "Internal Server Error",
                };
                let reply = format!(
                    "HTTP/1.1 {} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    response.0,
                    response.1.len(),
                );
                let _ = stream.write_all(reply.as_bytes()).await;
                let _ = stream.write_all(&response.1).await;
                let _ = stream.shutdown().await;
            }
            seen
        })
    }

    #[tokio::test]
    async fn typed_existence_uses_exact_private_api_routes() {
        let (root, socket) = api_root("ops");
        let listener = tokio::net::UnixListener::bind(&socket).unwrap();
        fs::set_permissions(&socket, fs::Permissions::from_mode(0o700)).unwrap();
        let server = serve_api(
            listener,
            vec![
                (
                    200,
                    r#"{"Name":"vol-a","Driver":"local","Mountpoint":"/tmp/vol-a","Labels":{},"Options":{},"Scope":"local"}"#.into(),
                ),
                (404, r#"{"message":"no such volume"}"#.into()),
                (200, "{}".into()),
                (404, r#"{"message":"no such container"}"#.into()),
                (200, "{}".into()),
                (404, r#"{"message":"no such image"}"#.into()),
                (500, r#"{"message":"boom"}"#.into()),
            ],
        )
        .await;

        let endpoint = discover(&env(&root)).unwrap();
        let engine = PodmanEngine::connect(&endpoint).unwrap();
        assert!(engine.volume_exists("vol-a").await.unwrap());
        assert!(!engine.volume_exists("vol-a").await.unwrap());
        assert!(engine.container_exists("ctr-a").await.unwrap());
        assert!(!engine.container_exists("ctr-a").await.unwrap());
        assert!(engine.image_exists("img-a").await.unwrap());
        assert!(!engine.image_exists("img-a").await.unwrap());
        assert!(matches!(
            engine.image_exists("img-b").await,
            Err(PodmanDiscoveryError::Api(_))
        ));

        // bollard 0.21 negotiates the API version through the client rather
        // than prefixing this Unix-socket request path; assert the exact
        // resource route (no query, fragment or extra segment) instead.
        let seen = server.await.unwrap();
        assert_eq!(seen[0], "GET /volumes/vol-a HTTP/1.1");
        assert_eq!(seen[1], "GET /volumes/vol-a HTTP/1.1");
        assert_eq!(seen[2], "GET /containers/ctr-a/json HTTP/1.1");
        assert_eq!(seen[3], "GET /containers/ctr-a/json HTTP/1.1");
        assert_eq!(seen[4], "GET /images/img-a/json HTTP/1.1");
        assert_eq!(seen[5], "GET /images/img-a/json HTTP/1.1");
        assert!(
            seen.iter().all(|line| !line.starts_with("DELETE ")),
            "typed existence must never issue a removal request: {seen:?}"
        );

        let _ = fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn libpod_info_reports_rootful_and_rootless_engines() {
        for (rootless, body) in [
            (
                false,
                r#"{"host":{"security":{"rootless":false}},"version":{"Version":"5.8.9"}}"#,
            ),
            (
                true,
                r#"{"host":{"security":{"rootless":true}},"version":{"Version":"5.8.9"}}"#,
            ),
        ] {
            let (root, socket) = api_root("libpod-info");
            let listener = tokio::net::UnixListener::bind(&socket).unwrap();
            fs::set_permissions(&socket, fs::Permissions::from_mode(0o700)).unwrap();
            let server = serve_api(
                listener,
                vec![(200, r#"{"ApiVersion":"1.40"}"#.into()), (200, body.into())],
            )
            .await;

            let endpoint = discover(&env(&root)).unwrap();
            let engine = PodmanEngine::connect(&endpoint).unwrap();
            let info = engine.info().await.unwrap();
            assert_eq!(
                info.pointer("/host/security/rootless")
                    .and_then(serde_json::Value::as_bool),
                Some(rootless),
                "libpod info must preserve host.security.rootless"
            );

            let seen = server.await.unwrap();
            assert_eq!(seen[1], "GET /v1.40/libpod/info HTTP/1.1");
            assert!(!seen[1].contains('?'), "libpod info path must be fixed");
            let _ = fs::remove_dir_all(root);
        }
    }

    #[test]
    fn api_version_parts_are_bounded() {
        for valid in ["1.40", "4.999", "1.0"] {
            assert!(valid_api_version(valid), "{valid} must be accepted");
        }
        for invalid in [
            "", ".", "1.", ".40", "1.40.0", "0.0", "10.0", "1.1000", "12345.1", "1.12345", "1.-1",
            "1.4a",
        ] {
            assert!(!valid_api_version(invalid), "{invalid} must be rejected");
        }
        assert!(!valid_api_version(&format!("1.{}", "9".repeat(100))));
        assert!(!valid_api_version(&format!("{}.1", "1".repeat(100))));
    }

    #[tokio::test]
    async fn libpod_info_rejects_non_success_status() {
        for status in [302u16, 500] {
            let (root, socket) = api_root("libpod-status");
            let listener = tokio::net::UnixListener::bind(&socket).unwrap();
            fs::set_permissions(&socket, fs::Permissions::from_mode(0o700)).unwrap();
            let server = serve_api(
                listener,
                vec![
                    (200, r#"{"ApiVersion":"1.40"}"#.into()),
                    (status, r#"{"host":{"security":{"rootless":false}}}"#.into()),
                ],
            )
            .await;
            let endpoint = discover(&env(&root)).unwrap();
            let engine = PodmanEngine::connect(&endpoint).unwrap();
            assert!(matches!(
                engine.info().await,
                Err(PodmanDiscoveryError::Api(_))
            ));
            let seen = server.await.unwrap();
            assert_eq!(seen[1], "GET /v1.40/libpod/info HTTP/1.1");
            let _ = fs::remove_dir_all(root);
        }
    }

    #[tokio::test]
    async fn libpod_info_rejects_oversized_body() {
        let body = format!(r#"{{"padding":"{}"}}"#, "x".repeat(MAX_INFO_BYTES)).into_bytes();
        assert!(body.len() > MAX_INFO_BYTES);
        let (root, socket) = api_root("libpod-large");
        let listener = tokio::net::UnixListener::bind(&socket).unwrap();
        fs::set_permissions(&socket, fs::Permissions::from_mode(0o700)).unwrap();
        let server = serve_api(
            listener,
            vec![(200, r#"{"ApiVersion":"1.40"}"#.into()), (200, body)],
        )
        .await;
        let endpoint = discover(&env(&root)).unwrap();
        let engine = PodmanEngine::connect(&endpoint).unwrap();
        assert!(matches!(
            engine.info().await,
            Err(PodmanDiscoveryError::Api(_))
        ));
        let _ = server.await;
        let _ = fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn libpod_info_times_out_when_endpoint_never_responds() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let (root, socket) = api_root("libpod-hang");
        let listener = tokio::net::UnixListener::bind(&socket).unwrap();
        fs::set_permissions(&socket, fs::Permissions::from_mode(0o700)).unwrap();
        let server = tokio::spawn(async move {
            if let Ok(Ok((mut stream, _))) =
                tokio::time::timeout(Duration::from_secs(5), listener.accept()).await
            {
                let mut chunk = [0u8; 1024];
                let _ = stream.read(&mut chunk).await;
                let _ = stream
                    .write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 21\r\nConnection: close\r\n\r\n{\"ApiVersion\":\"1.40\"}",
                    )
                    .await;
                let _ = stream.shutdown().await;
            }
            if let Ok(Ok((mut stream, _))) =
                tokio::time::timeout(Duration::from_secs(5), listener.accept()).await
            {
                let mut chunk = [0u8; 1024];
                let _ = stream.read(&mut chunk).await;
                tokio::time::sleep(Duration::from_secs(60)).await;
                drop(stream);
            }
        });

        let endpoint = discover(&env(&root)).unwrap();
        let engine = PodmanEngine::connect(&endpoint).unwrap();
        let started = std::time::Instant::now();
        assert!(matches!(
            engine.info().await,
            Err(PodmanDiscoveryError::Api(_))
        ));
        assert!(started.elapsed() >= API_TIMEOUT);

        server.abort();
        let _ = fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn non_existence_404_is_a_typed_error() {
        let (root, socket) = api_root("version-404");
        let listener = tokio::net::UnixListener::bind(&socket).unwrap();
        fs::set_permissions(&socket, fs::Permissions::from_mode(0o700)).unwrap();
        let server = serve_api(listener, vec![(404, r#"{"message":"not found"}"#.into())]).await;

        let endpoint = discover(&env(&root)).unwrap();
        let engine = PodmanEngine::connect(&endpoint).unwrap();
        assert!(matches!(
            engine.version().await,
            Err(PodmanDiscoveryError::Api(_))
        ));

        let seen = server.await.unwrap();
        assert!(seen[0].starts_with("GET ") && seen[0].ends_with(" HTTP/1.1"));
        let _ = fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn non_responsive_private_api_times_out() {
        let (root, socket) = api_root("hang");
        let listener = tokio::net::UnixListener::bind(&socket).unwrap();
        fs::set_permissions(&socket, fs::Permissions::from_mode(0o700)).unwrap();
        let server = tokio::spawn(async move {
            if let Ok((stream, _)) = listener.accept().await {
                tokio::time::sleep(Duration::from_secs(60)).await;
                drop(stream);
            }
        });

        let endpoint = discover(&env(&root)).unwrap();
        let engine = PodmanEngine::connect(&endpoint).unwrap();
        let started = std::time::Instant::now();
        assert!(matches!(
            engine.version().await,
            Err(PodmanDiscoveryError::Api(_))
        ));
        assert!(started.elapsed() >= API_TIMEOUT);

        server.abort();
        let _ = fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn invalid_image_reference_is_rejected_before_the_request() {
        let temp = TempSocket::new();
        let endpoint = discover(&env(&temp.root)).unwrap();
        let engine = PodmanEngine::connect(&endpoint).unwrap();
        for invalid in ["img?x=1", "img#fragment", "img name", "../img", ""] {
            assert!(matches!(
                engine.image_exists(invalid).await,
                Err(PodmanDiscoveryError::InvalidResource(_))
            ));
        }
    }

    #[test]
    fn rejects_symlinks_regular_files_and_missing_sockets() {
        let temp = TempSocket::new();
        let link = temp.root.join("podman/link.sock");
        std::os::unix::fs::symlink(&temp.socket, &link).unwrap();
        let mut input = env(&temp.root);
        input.container_host = Some(format!("unix://{}", link.display()));
        assert!(matches!(
            discover(&input),
            Err(PodmanDiscoveryError::Symlink(_))
        ));

        let regular = temp.root.join("podman/regular.sock");
        fs::write(&regular, b"not a socket").unwrap();
        input.container_host = Some(format!("unix://{}", regular.display()));
        assert!(matches!(
            discover(&input),
            Err(PodmanDiscoveryError::NotSocket(_))
        ));

        input.container_host = Some(format!(
            "unix://{}",
            temp.root.join("podman/missing.sock").display()
        ));
        assert!(matches!(
            discover(&input),
            Err(PodmanDiscoveryError::Unavailable(_))
        ));
    }
}
