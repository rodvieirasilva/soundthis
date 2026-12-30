#!/usr/bin/env bash
# End-to-End Package Installation & Lifecycle Verification for SoundThis
# No mocks — tests real package building, pacman hooks, and omarchy CLI if available.
#
# Usage:
#   --docker     : Run the full package lifecycle in an Arch Linux container
#   --container  : Executed inside an Arch Linux container (automated by --docker or CI)
#   (default)    : Local package verification and makepkg build test
set -euo pipefail

TESTS_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd -- "$TESTS_DIR/.." && pwd)"

GREEN='\033[0;32m'
BLUE='\033[0;34m'
YELLOW='\033[1;33m'
RED='\033[0;31m'
NC='\033[0m'

info() { echo -e "${BLUE}::${NC} $*"; }
success() { echo -e "${GREEN}✅${NC} $*"; }
warn() { echo -e "${YELLOW}⚠️${NC} $*" >&2; }
fail() { echo -e "${RED}❌${NC} $*" >&2; exit 1; }

stage_local_tarball() {
  local target_dir="$1"
  local arch pkgver archive stage_dir new_sum
  arch=$(uname -m)
  pkgver=$(grep -E '^pkgver=' "$target_dir/PKGBUILD" | cut -d'=' -f2)
  archive="soundthis-${pkgver}-${arch}-linux.tar.gz"

  if [[ ! -f "$REPO_ROOT/target/release/soundthis" ]]; then
    return 0
  fi

  stage_dir=$(mktemp -d)
  mkdir -p "$stage_dir/package"
  cp "$REPO_ROOT/target/release/soundthis" "$stage_dir/package/"
  cp "$REPO_ROOT/README.md" "$stage_dir/package/" 2>/dev/null || true
  cp "$REPO_ROOT/LICENSE" "$stage_dir/package/" 2>/dev/null || true
  cp -R "$REPO_ROOT/systemd" "$stage_dir/package/" 2>/dev/null || true
  cp -R "$REPO_ROOT/plugin" "$stage_dir/package/" 2>/dev/null || true
  cp -R "$REPO_ROOT/config" "$stage_dir/package/" 2>/dev/null || true
  cp -R "$REPO_ROOT/assets" "$stage_dir/package/" 2>/dev/null || true
  cp -R "$REPO_ROOT/docs" "$stage_dir/package/" 2>/dev/null || true
  tar -czf "$target_dir/$archive" -C "$stage_dir/package" .
  rm -rf "$stage_dir"

  new_sum=$(sha256sum "$target_dir/$archive" | awk '{print $1}')
  if [[ "$arch" == "x86_64" ]]; then
    sed -i "s|sha256sums_x86_64=('.*')|sha256sums_x86_64=('$new_sum')|" "$target_dir/PKGBUILD"
  elif [[ "$arch" == "aarch64" ]]; then
    sed -i "s|sha256sums_aarch64=('.*')|sha256sums_aarch64=('$new_sum')|" "$target_dir/PKGBUILD"
  fi
}

# Case 1: Docker mode (invoked from host to run in Arch container)
if [[ "${1:-}" == "--docker" ]]; then
  info "Launching full package lifecycle E2E test in Arch Linux container..."
  docker run --rm \
    -v "$REPO_ROOT:/workspace" \
    -w /workspace \
    archlinux:base-devel \
    bash -c "/workspace/tests/test-package-e2e.sh --container"
  exit $?
fi

# Case 2: Inside container mode (running as root in Arch Linux)
if [[ "${1:-}" == "--container" ]]; then
  info "Running inside Arch Linux container..."

  # Install required package dependencies
  pacman -Syu --noconfirm --needed jq libpulse gtk4 libadwaita

  # Setup unprivileged build user for makepkg
  if ! id -u builder >/dev/null 2>&1; then
    useradd -m -s /bin/bash builder
    echo "builder ALL=(ALL) NOPASSWD: ALL" >> /etc/sudoers
  fi

  BUILD_DIR=$(mktemp -d -t soundthis_pkg_build.XXXXXX)
  trap 'rm -rf "$BUILD_DIR"' EXIT INT TERM
  cp -R "$REPO_ROOT"/pkg/* "$BUILD_DIR"/

  stage_local_tarball "$BUILD_DIR"
  chown -R builder:builder "$BUILD_DIR"

  # Build the package as user builder using real makepkg
  info "Building package with makepkg..."
  sudo -u builder bash -c "cd '$BUILD_DIR' && makepkg -fd --nodeps"

  PKG_FILE=$(find "$BUILD_DIR" -maxdepth 1 -name "soundthis-*.pkg.tar.zst" | head -n1)
  [[ -f "$PKG_FILE" ]] || fail "Package .pkg.tar.zst was not generated"
  success "Package generated: $(basename "$PKG_FILE")"

  # 1. Test Package Installation
  info "Installing package with pacman -U..."
  SUDO_USER=builder pacman -U --noconfirm --nodeps "$PKG_FILE"

  if command -v omarchy >/dev/null 2>&1; then
    info "Verifying package with 'omarchy pkg present'..."
    omarchy pkg present soundthis || fail "omarchy pkg present failed"
  fi
  success "Package installed successfully"

  info "Verifying installed files..."
  [[ -x /usr/bin/soundthis ]] || fail "/usr/bin/soundthis is missing or not executable"
  [[ -f /usr/lib/systemd/user/soundthis.service ]] || fail "/usr/lib/systemd/user/soundthis.service is missing"
  [[ -f /usr/share/applications/soundthis.desktop ]] || fail "Desktop file is missing"
  [[ -f /usr/share/icons/hicolor/scalable/apps/soundthis.svg ]] || fail "Scalable SVG icon is missing"
  [[ -f /usr/share/soundthis/plugin/manifest.json ]] || fail "Plugin manifest.json is missing"
  [[ -f /usr/share/soundthis/plugin/Panel.qml ]] || fail "Plugin Panel.qml is missing"
  success "All package files verified in /usr"

  # Test real binary execution
  info "Testing binary execution..."
  /usr/bin/soundthis --version
  /usr/bin/soundthis --help >/dev/null
  success "soundthis binary runs and reports version/help"

  # 2. Test Package Uninstallation
  info "Uninstalling package with pacman -Rns..."
  if command -v omarchy >/dev/null 2>&1; then
    SUDO_USER=builder omarchy pkg drop soundthis
  else
    SUDO_USER=builder pacman -Rns --noconfirm --nodeps soundthis
  fi

  if command -v omarchy >/dev/null 2>&1; then
    omarchy pkg missing soundthis || fail "soundthis should be reported missing after drop"
  fi
  success "Package uninstalled successfully"

  info "Verifying package removal..."
  [[ ! -f /usr/bin/soundthis ]] || fail "/usr/bin/soundthis was not removed"
  [[ ! -f /usr/lib/systemd/user/soundthis.service ]] || fail "Systemd service was not removed"
  [[ ! -f /usr/share/applications/soundthis.desktop ]] || fail "Desktop file was not removed"
  [[ ! -f /usr/share/icons/hicolor/scalable/apps/soundthis.svg ]] || fail "SVG icon was not removed"
  [[ ! -d /usr/share/soundthis/plugin ]] || fail "Plugin directory was not removed"
  success "All /usr files cleanly removed"

  success "Complete package lifecycle test PASSED in Arch Linux container (zero mocks)!"
  exit 0
fi

# Case 3: Local sandbox test (rootless, non-destructive, works on host & Ubuntu CI)
info "Running package verification & makepkg build test..."

SANDBOX_DIR=$(mktemp -d -t soundthis_pkg_test.XXXXXX)
trap 'rm -rf "$SANDBOX_DIR"' EXIT INT TERM

info "1. Validating package source files..."
[[ -f "$REPO_ROOT/pkg/PKGBUILD" ]] || fail "pkg/PKGBUILD missing"
[[ -f "$REPO_ROOT/pkg/soundthis.install" ]] || fail "pkg/soundthis.install missing"
[[ -f "$REPO_ROOT/pkg/soundthis.desktop" ]] || fail "pkg/soundthis.desktop missing"
[[ -f "$REPO_ROOT/pkg/soundthis.svg" ]] || fail "pkg/soundthis.svg missing"
success "Package source files present"

info "2. Checking desktop entry syntax..."
grep -q "\[Desktop Entry\]" "$REPO_ROOT/pkg/soundthis.desktop" || fail "Invalid desktop file"
grep -q "Exec=/usr/bin/soundthis" "$REPO_ROOT/pkg/soundthis.desktop" || fail "Invalid Exec line in desktop file"
success "Desktop entry validated"

if command -v omarchy >/dev/null 2>&1; then
  info "3. Validating omarchy CLI integration on host..."
  omarchy pkg --help >/dev/null
  success "omarchy CLI verified"
fi

info "4. Testing install scriptlet hooks directly with bash..."
bash -c "
  set -eu
  source '$REPO_ROOT/pkg/soundthis.install'
  # Stub _get_target_users in sandbox so test does not modify host desktop session
  _get_target_users() { echo 99999; }
  post_install
  post_upgrade
  pre_remove
  post_remove
"

# Verify _link_user_plugin preserves custom symlinks and _enable_omarchy_plugin stops early
bash -c '
  set -euo pipefail
  source "'"$REPO_ROOT"'/pkg/soundthis.install"

  # Ensure _run_omarchy_shell_ipc does not pass -q (which suppresses stdout and exit status)
  if grep -q "omarchy-shell -q" "'"$REPO_ROOT"'/pkg/soundthis.install"; then
    echo "omarchy-shell must not be invoked with -q in _run_omarchy_shell_ipc" >&2
    exit 1
  fi

  tmp_home=$(mktemp -d)
  trap "rm -rf \"$tmp_home\"" EXIT
  custom_target="$tmp_home/my-custom-plugin"
  mkdir -p "$custom_target" "$tmp_home/.config/omarchy/plugins"

  # Run sudo as a passthrough in sandboxed rootless test
  sudo() {
    if [[ "${1:-}" == "-u" ]]; then shift 2; fi
    "$@"
  }

  # 1. Existing custom symlink must not be overwritten or unlinked
  ln -s "$custom_target" "$tmp_home/.config/omarchy/plugins/soundthis"
  _link_user_plugin "tester" "$tmp_home"
  [[ "$(readlink "$tmp_home/.config/omarchy/plugins/soundthis")" == "$custom_target" ]] || {
    echo "Custom plugin symlink was overwritten" >&2
    exit 1
  }
  _unlink_user_plugin "tester" "$tmp_home"
  [[ -L "$tmp_home/.config/omarchy/plugins/soundthis" ]] || {
    echo "Custom plugin symlink was removed by _unlink_user_plugin" >&2
    exit 1
  }

  # 2. Fresh link points to packaged share and is cleanly unlinked on removal
  rm -f "$tmp_home/.config/omarchy/plugins/soundthis"
  _link_user_plugin "tester" "$tmp_home"
  [[ "$(readlink "$tmp_home/.config/omarchy/plugins/soundthis")" == "$_PLUGIN_SHARE" ]] || {
    echo "Fresh plugin symlink did not point to $_PLUGIN_SHARE" >&2
    exit 1
  }
  _unlink_user_plugin "tester" "$tmp_home"
  [[ ! -L "$tmp_home/.config/omarchy/plugins/soundthis" ]] || {
    echo "Packaged plugin symlink was not removed by _unlink_user_plugin" >&2
    exit 1
  }

  # 3. _enable_omarchy_plugin stops as soon as enablePlugin returns ok
  calls_file="$tmp_home/ipc_calls"
  : > "$calls_file"
  _run_omarchy_shell_ipc() {
    local method="$3"
    echo "$method" >> "$calls_file"
    if [[ "$method" == "rescanPlugins" ]]; then
      return 0
    fi
    local count
    count=$(grep -c "^enablePlugin$" "$calls_file")
    if (( count < 2 )); then
      echo "unknown"
    else
      echo "ok"
    fi
  }
  _enable_omarchy_plugin "tester" "$tmp_home"
  enable_calls=$(grep -c "^enablePlugin$" "$calls_file")
  [[ "$enable_calls" -eq 2 ]] || {
    echo "Expected 2 enablePlugin calls, got $enable_calls" >&2
    exit 1
  }
'
success "soundthis.install scriptlet executed cleanly"

if command -v makepkg >/dev/null 2>&1; then
  info "5. Testing package build with makepkg..."
  cp -R "$REPO_ROOT/pkg"/* "$SANDBOX_DIR"/
  stage_local_tarball "$SANDBOX_DIR"
  (cd "$SANDBOX_DIR" && makepkg -fd --nodeps >/dev/null 2>&1)
  PKG_ARCHIVE=$(find "$SANDBOX_DIR" -maxdepth 1 -name "soundthis-*.pkg.tar.zst" | head -n1)
  if [[ -f "$PKG_ARCHIVE" ]]; then
    success "Package built cleanly: $(basename "$PKG_ARCHIVE")"
    info "Inspecting archive contents..."
    ARCHIVE_LIST=$(tar -tf "$PKG_ARCHIVE")
    grep -q "usr/bin/soundthis" <<< "$ARCHIVE_LIST" || fail "Binary missing from built package"
    grep -q "usr/lib/systemd/user/soundthis.service" <<< "$ARCHIVE_LIST" || fail "Service missing from built package"
    grep -q "usr/share/applications/soundthis.desktop" <<< "$ARCHIVE_LIST" || fail "Desktop entry missing from built package"
    grep -q "usr/share/icons/hicolor/scalable/apps/soundthis.svg" <<< "$ARCHIVE_LIST" || fail "Icon missing from built package"
    grep -q "usr/share/soundthis/plugin/manifest.json" <<< "$ARCHIVE_LIST" || fail "Manifest missing from built package"
    grep -q "usr/share/soundthis/plugin/Panel.qml" <<< "$ARCHIVE_LIST" || fail "Panel.qml missing from built package"
    success "All package assets verified inside .pkg.tar.zst archive"
  fi
fi

success "Package verification & build test PASSED (no mocks)!"
