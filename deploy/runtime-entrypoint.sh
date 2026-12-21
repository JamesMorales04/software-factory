#!/bin/sh
set -eu

if [ "$(id -u)" != "0" ]; then
  echo "factory-runtime: the dedicated engine must start as root inside its rootless container" >&2
  exit 78
fi

if [ ! -r /proc/self/uid_map ]; then
  echo "factory-runtime: cannot verify the outer user namespace; refusing to start" >&2
  exit 78
fi
if awk 'NF != 3 { bad=1 } $1 == 0 && $2 == 0 { bad=1 } END { exit bad ? 0 : 1 }'   /proc/self/uid_map; then
  echo "factory-runtime: the outer container maps root to host root or has an unreadable/malformed user namespace; rootless Podman is required" >&2
  exit 78
fi

# Config is required; rootfs bundles are optional so a failed one-shot bundle
# build cannot keep the runtime broker and the rest of the stack from starting.
# Each wait is bounded and an absent optional bundle is reported explicitly.
wait_for_file() {
  path="$1"
  label="$2"
  seconds="$3"
  required="${4:-0}"
  waited=0
  while [ ! -f "$path" ]; do
    if [ "$waited" -ge "$seconds" ]; then
      if [ "$required" = "1" ]; then
        echo "factory-runtime: required $label did not become ready within ${seconds}s: $path" >&2
        exit 78
      fi
      echo "factory-runtime: optional $label bundle unavailable after ${seconds}s; continuing without it" >&2
      return 1
    fi
    sleep 1
    waited=$((waited + 1))
  done
  return 0
}

wait_for_file /config/.ready config "${FACTORY_RUNTIME_CONFIG_TIMEOUT_SECS:-120}" 1
wait_for_file /bundles/provider-rootfs.tar.ready provider "${FACTORY_RUNTIME_PROVIDER_BUNDLE_TIMEOUT_SECS:-300}" 0 || true
wait_for_file /bundles/dependency-rootfs.tar.ready dependency "${FACTORY_RUNTIME_DEPENDENCY_BUNDLE_TIMEOUT_SECS:-120}" 0 || true
wait_for_file /bundles/environment-builder-rootfs.tar.ready environment-builder "${FACTORY_RUNTIME_BUILDER_BUNDLE_TIMEOUT_SECS:-120}" 0 || true

if [ ! -f /sys/fs/cgroup/cgroup.controllers ]; then
  echo "factory-runtime: cgroup v2 is required for bounded child execution" >&2
  exit 78
fi

# Rootless netavark creates a bridge on first attachment and configures its
# namespaced network sysctls. The outer container's read-only root filesystem
# exposes /proc/sys read-only, so make only this mount writable. The sysctls
# remain scoped to the runtime container's network namespace; no host sysctl is
# changed and the dependency path fails closed if the engine cannot configure
# its private bridge.
if ! mount -o remount,rw /proc/sys 2>/dev/null; then
  echo "factory-runtime: /proc/sys is not writable; private bridge setup may be unavailable" >&2
fi

# Podman mounts /sys/fs/cgroup read-only by default. The dedicated engine owns
# only its own delegated subtree; remounting cgroup2 here does not grant host
# cgroup authority.
mount -t cgroup2 none /sys/fs/cgroup 2>/dev/null || true
mkdir -p /sys/fs/cgroup/runtime
for pid in $(cat /sys/fs/cgroup/cgroup.procs); do
  echo "$pid" > /sys/fs/cgroup/runtime/cgroup.procs 2>/dev/null || true
done
if ! echo "+cpu +memory +pids" > /sys/fs/cgroup/cgroup.subtree_control 2>/dev/null; then
  echo "factory-runtime: cannot enable cgroup controllers for child execution" >&2
  exit 78
fi
for controller in cpu memory pids; do
  if ! grep -qw "$controller" /sys/fs/cgroup/cgroup.subtree_control; then
    echo "factory-runtime: cgroup controller $controller is unavailable" >&2
    exit 78
  fi
done

mkdir -p /var/lib/containers/tmp
export TMPDIR=/var/lib/containers/tmp

# The broker reaches the private engine through a local Unix API socket. The
# socket is created only inside this runtime container, owned by root and
# never published or mounted into another container. The broker API remains the
# external boundary; the engine socket is not a host socket or a fallback.
mkdir -p /run/podman
chmod 700 /run/podman
podman system service --time=0 --log-level=error unix:///run/podman/podman.sock &
podman_service_pid=$!
broker_pid=""
cleanup_runtime_children() {
  trap - EXIT INT TERM
  if [ -n "$broker_pid" ] && kill -0 "$broker_pid" 2>/dev/null; then
    kill -TERM "$broker_pid" 2>/dev/null || true
  fi
  if [ -n "$broker_pid" ]; then
    wait "$broker_pid" 2>/dev/null || true
  fi
  if kill -0 "$podman_service_pid" 2>/dev/null; then
    kill -TERM "$podman_service_pid" 2>/dev/null || true
  fi
  wait "$podman_service_pid" 2>/dev/null || true
}
trap cleanup_runtime_children EXIT
trap 'exit 143' INT TERM

ready=0
for _ in $(seq 1 100); do
  if [ -S /run/podman/podman.sock ]; then
    ready=1
    break
  fi
  if ! kill -0 "$podman_service_pid" 2>/dev/null; then
    break
  fi
  sleep 0.1
done
if [ "$ready" != "1" ] || [ ! -S /run/podman/podman.sock ]; then
  echo "factory-runtime: private Podman API socket did not become ready" >&2
  exit 78
fi
chmod 700 /run/podman/podman.sock
export CONTAINER_HOST=unix:///run/podman/podman.sock

# Keep the entrypoint alive as the supervisor: it reaps both children, forwards
# termination to the broker, and stops the private engine if either child dies.
/usr/local/bin/factory-runtime-broker &
broker_pid=$!
while kill -0 "$broker_pid" 2>/dev/null; do
  if ! kill -0 "$podman_service_pid" 2>/dev/null; then
    wait "$podman_service_pid" 2>/dev/null || true
    echo "factory-runtime: private Podman service exited unexpectedly" >&2
    kill -TERM "$broker_pid" 2>/dev/null || true
    wait "$broker_pid" 2>/dev/null || true
    exit 78
  fi
  sleep 1
done
status=0
wait "$broker_pid" || status=$?
exit "$status"
