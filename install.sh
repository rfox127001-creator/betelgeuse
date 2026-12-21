#!/usr/bin/env bash
set -euo pipefail

reader_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
bin_dir="$HOME/.local/bin"
desktop_dir="$HOME/.local/share/applications"
icon_svg_dir="$HOME/.local/share/icons/hicolor/scalable/apps"
icon_png_dir="$HOME/.local/share/icons/hicolor/256x256/apps"

if [ -f "$reader_dir/betelgeuse" ]; then
    # Release archive: the program is already built.
    built="$reader_dir/betelgeuse"
else
    # The built-in translator needs CMake and a C++ compiler; without them the reader still builds.
    features=()
    if command -v cmake >/dev/null 2>&1 && command -v c++ >/dev/null 2>&1; then
        features=(--features built-in-translator)
    else
        echo 'Building without the built-in translator. To include it, install cmake and a C++ compiler (gcc-c++ or g++), then run this again.'
    fi
    # Set the target location explicitly so Cargo configuration cannot put the binary elsewhere.
    cargo build --release --locked --manifest-path "$reader_dir/Cargo.toml" --target-dir "$reader_dir/target" ${features[@]+"${features[@]}"}
    built="$reader_dir/target/release/betelgeuse"
fi
install -Dm755 "$built" "$bin_dir/betelgeuse"
install -Dm644 "$reader_dir/assets/betelgeuse.svg" "$icon_svg_dir/betelgeuse.svg"
install -Dm644 "$reader_dir/assets/betelgeuse.png" "$icon_png_dir/betelgeuse.png"
install -d "$desktop_dir"
cat > "$desktop_dir/betelgeuse.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=Betelgeuse
Comment=Native Rust PDF and EPUB reader with Eye Care and Persian translation
Exec="$bin_dir/betelgeuse" %F
Icon=betelgeuse
Terminal=false
Categories=Office;Viewer;
MimeType=application/pdf;application/epub+zip;
DESKTOP

if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$desktop_dir"
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -f -t "$HOME/.local/share/icons/hicolor" >/dev/null 2>&1 || true
fi

if ! command -v pdftoppm >/dev/null 2>&1; then
    echo 'PDF files also need Poppler: sudo dnf install poppler-utils  (or: sudo apt install poppler-utils)'
fi
printf 'Installed %s and %s\n' "$bin_dir/betelgeuse" "$desktop_dir/betelgeuse.desktop"
case ":$PATH:" in
    *":$bin_dir:"*) ;;
    *) printf 'Add %s to PATH in your desktop session and terminal, then sign in again.\n' "$bin_dir" ;;
esac
