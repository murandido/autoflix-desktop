#!/bin/sh
# Installs Autoflix for the current user: the `autoflix` command, an app menu entry and the
# dock icon. Run it from the extracted release folder. `./install.sh --uninstall` removes them.
set -eu

here=$(cd "$(dirname "$0")" && pwd)
bin="${XDG_BIN_HOME:-$HOME/.local/bin}/autoflix"
data="${XDG_DATA_HOME:-$HOME/.local/share}"
icon="$data/icons/hicolor/1024x1024/apps/autoflix.png"
# Window lists that look an icon up by the window's app ID (wf-shell's, for one) need it named
# after that ID, in a size folder the hicolor theme lists. The 1024px image is scaled to fit.
app_id_icon="$data/icons/hicolor/512x512/apps/io.github.murandido.autoflix.png"
launcher="$data/applications/io.github.murandido.autoflix.desktop"

refresh_menus() {
	update-desktop-database "$data/applications" >/dev/null 2>&1 || true
	gtk-update-icon-cache -q -t "$data/icons/hicolor" >/dev/null 2>&1 || true
}

if [ "${1:-}" = "--uninstall" ]; then
	rm -f "$bin" "$icon" "$app_id_icon" "$launcher"
	refresh_menus
	echo "Autoflix removed. Your settings and sign-ins were kept."
	exit 0
fi

install -Dm755 "$here/autoflix" "$bin"
install -Dm644 "$here/autoflix.png" "$icon"
install -Dm644 "$here/autoflix.png" "$app_id_icon"

# Desktop sessions often don't search ~/.local/bin, so the launcher names the exact files.
escape() { printf '%s' "$1" | sed 's/[\\&|]/\\&/g'; }
mkdir -p "$(dirname "$launcher")"
sed -e "s|^Exec=.*|Exec=\"$(escape "$bin")\"|" \
	-e "s|^Icon=.*|Icon=$(escape "$icon")|" \
	"$here/io.github.murandido.autoflix.desktop" >"$launcher"
chmod 644 "$launcher"
refresh_menus

echo "Autoflix installed. Open it from your app menu, or run: $bin"
