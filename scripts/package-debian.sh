#!/usr/bin/env bash
set -euo pipefail

VERSION="27.1.7"
ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
DIST_DIR="$ROOT_DIR/dist"

cd "$ROOT_DIR"
if [[ -f "$HOME/.cargo/env" ]]; then
    # shellcheck disable=SC1091
    source "$HOME/.cargo/env"
fi

cargo build --release -p fossbooks-desktop -p fossbooks-db -p fossbooks-launcher

ARCH="$(dpkg --print-architecture 2>/dev/null || echo amd64)"
STAGE_TAR="$DIST_DIR/stage_linux_tar"
STAGE_APP="$DIST_DIR/stage_linux_app_deb"
STAGE_DB="$DIST_DIR/stage_linux_db_deb"
STAGE_LCH="$DIST_DIR/stage_linux_lch_deb"
rm -rf "$STAGE_TAR" "$STAGE_APP" "$STAGE_DB" "$STAGE_LCH"
mkdir -p "$DIST_DIR" "$STAGE_TAR" \
    "$STAGE_APP/DEBIAN" "$STAGE_APP/usr/bin" "$STAGE_APP/usr/share/applications" "$STAGE_APP/usr/share/icons/hicolor/128x128/apps" \
    "$STAGE_DB/DEBIAN" "$STAGE_DB/usr/bin" "$STAGE_DB/usr/lib/systemd/user" \
    "$STAGE_LCH/DEBIAN" "$STAGE_LCH/usr/bin" "$STAGE_LCH/usr/share/applications" "$STAGE_LCH/usr/share/icons/hicolor/64x64/apps"

REL_APP="$ROOT_DIR/target/release/fossbooks"
REL_DB="$ROOT_DIR/target/release/fossbooks-db"
REL_LCH="$ROOT_DIR/target/release/fossbooks-launcher"

install -m 0755 "$REL_APP" "$DIST_DIR/fossbooks-linux-${ARCH}"
install -m 0755 "$REL_DB" "$DIST_DIR/fossbooks-db-linux-${ARCH}"
install -m 0755 "$REL_LCH" "$DIST_DIR/fossbooks-launcher-linux-${ARCH}"

install -m 0755 "$REL_APP" "$STAGE_TAR/fossbooks"
install -m 0755 "$REL_DB" "$STAGE_TAR/fossbooks-db"
install -m 0755 "$REL_LCH" "$STAGE_TAR/fossbooks-launcher"
cp -f "$ROOT_DIR/README.md" "$STAGE_TAR/README.md"
cp -f "$ROOT_DIR/LICENSE" "$STAGE_TAR/LICENSE"
tar -C "$STAGE_TAR" -czf "$DIST_DIR/FOSSBooks-v${VERSION}-linux-${ARCH}.tar.gz" .

install -m 0755 "$REL_APP" "$STAGE_APP/usr/bin/fossbooks"
install -m 0644 "$ROOT_DIR/assets/branding/fossbooks-logo-128.png" "$STAGE_APP/usr/share/icons/hicolor/128x128/apps/fossbooks.png"
cat > "$STAGE_APP/usr/share/applications/fossbooks.desktop" <<'EOF'
[Desktop Entry]
Type=Application
Name=FOSSBooks
Comment=64-bit Double-Entry Accounting and Inventory Suite
Exec=/usr/bin/fossbooks
Icon=fossbooks
Terminal=false
Categories=Office;Finance;
StartupNotify=false
EOF
cat > "$STAGE_APP/DEBIAN/control" <<EOF
Package: fossbooks
Version: ${VERSION}
Section: utils
Priority: optional
Architecture: ${ARCH}
Maintainer: Justin Earl <139028643+sworrl@users.noreply.github.com>
Depends: libc6, libgl1, libxkbcommon0
Homepage: https://github.com/sworrl/FOSSBooks
Description: FOSSBooks 64-bit double-entry accounting desktop application
 Multi-edition accounting, inventory, PDF printing, and Urðarbrunnr storage client.
EOF
dpkg-deb --build --root-owner-group "$STAGE_APP" "$DIST_DIR/fossbooks_${VERSION}_${ARCH}.deb" >/dev/null

install -m 0755 "$REL_DB" "$STAGE_DB/usr/bin/fossbooks-db"
cat > "$STAGE_DB/usr/lib/systemd/user/fossbooks-db.service" <<'EOF'
[Unit]
Description=FOSSBooks Urdarbrunnr Encrypted Database Server
After=network-online.target

[Service]
Type=simple
ExecStart=/usr/bin/fossbooks-db
Restart=on-failure
RestartSec=3

[Install]
WantedBy=default.target
EOF
cat > "$STAGE_DB/DEBIAN/control" <<EOF
Package: fossbooks-db
Version: ${VERSION}
Section: database
Priority: optional
Architecture: ${ARCH}
Maintainer: Justin Earl <139028643+sworrl@users.noreply.github.com>
Depends: libc6
Homepage: https://github.com/sworrl/FOSSBooks
Description: FOSSBooks Urdarbrunnr encrypted multi-user database server
 Encrypted copy-on-write database daemon with HMAC-SHA512 RPC and HTTP/WS API.
EOF
dpkg-deb --build --root-owner-group "$STAGE_DB" "$DIST_DIR/fossbooks-db_${VERSION}_${ARCH}.deb" >/dev/null

install -m 0755 "$REL_LCH" "$STAGE_LCH/usr/bin/fossbooks-launcher"
install -m 0644 "$ROOT_DIR/assets/branding/fossbooks-logo-64.png" "$STAGE_LCH/usr/share/icons/hicolor/64x64/apps/fossbooks-launcher.png"
cat > "$STAGE_LCH/usr/share/applications/fossbooks-launcher.desktop" <<'EOF'
[Desktop Entry]
Type=Application
Name=FOSSBooks Launcher
Comment=FOSSBooks Desktop Suite Launcher and Verified Updater (powered by Gantry)
Exec=/usr/bin/fossbooks-launcher
Icon=fossbooks-launcher
Terminal=false
Categories=Office;Finance;
StartupNotify=false
EOF
cat > "$STAGE_LCH/DEBIAN/control" <<EOF
Package: fossbooks-launcher
Version: ${VERSION}
Section: utils
Priority: optional
Architecture: ${ARCH}
Maintainer: Justin Earl <139028643+sworrl@users.noreply.github.com>
Depends: libc6, libgl1, libxkbcommon0
Homepage: https://github.com/sworrl/FOSSBooks
Description: FOSSBooks desktop suite launcher and SHA-256 updater (powered by Gantry)
 Launches FOSSBooks, fossbooks-db, and verifies signed GitHub Releases.
EOF
dpkg-deb --build --root-owner-group "$STAGE_LCH" "$DIST_DIR/fossbooks-launcher_${VERSION}_${ARCH}.deb" >/dev/null

rm -rf "$STAGE_TAR" "$STAGE_APP" "$STAGE_DB" "$STAGE_LCH"
(
    cd "$DIST_DIR"
    sha256sum "fossbooks-linux-${ARCH}" "fossbooks-db-linux-${ARCH}" "fossbooks-launcher-linux-${ARCH}" "FOSSBooks-v${VERSION}-linux-${ARCH}.tar.gz" "fossbooks_${VERSION}_${ARCH}.deb" "fossbooks-db_${VERSION}_${ARCH}.deb" "fossbooks-launcher_${VERSION}_${ARCH}.deb" > SHA256SUMS-linux.txt
)
ls -lh "$DIST_DIR"/fossbooks* "$DIST_DIR"/FOSSBooks-v"${VERSION}"-linux-"${ARCH}".tar.gz
