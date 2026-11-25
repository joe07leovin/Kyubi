# Installer branding: Kyubi's mark on every installer
Status: BUILT (owner 2026-11-22: "the installer must carry Kyubi's mark")

Branch: main-work/installer-branding, from main-work/release-0.3. Never push to main.

## Why
The installers showed NSIS's default icon and plain pages: nothing said Kyubi.

## Fix
`tools/brand_images.py <out>` draws docs/designs/logo/kyubi-light.svg (Pillow only; the logo is
plain M/L/C/Z paths, the fox even-odd) at build time, never committed: kyubi.ico (16-256 px),
side.bmp 164x314 and header.bmp 150x57 (ground --bg-1, ink --fg-1, Jost wordmark, flat),
kyubi.icns, and a hicolor icon theme (PNG 16-512 plus the SVG).

## Where it goes
- Windows: package_install.py makes it before makensis (`BRAND`); MUI icon, uninstall icon,
  welcome/finish and header images, Start menu shortcut (opens the sign-in page) and the
  Programs list icon. kyubi.exe: build.rs embeds `KYUBI_ICON` with the SDK's rc.exe (MSVC only;
  no new crate); release.yml finds rc.exe and sets both. Without `KYUBI_ICON`, nothing embedded.
- Linux .deb/.rpm: /usr/share/icons/hicolor and /usr/share/applications/kyubi.desktop.
- macOS: kyubi.icns beside the program (Library/Kyubi); the pkg itself has no icon to set.
- CI and release install Pillow 12.3.0 (pinned in checks.toml `python_fixtures`, MIT-CMU).

## Result
| Check | Result |
|---|---|
| test_brand_images (sizes, formats, clear corners, flat ground) | passed |
| test_install_roles (NSIS compiled, warnings as errors), test_line_endings | 18 passed |
| package_install linux (fake program): .deb/.rpm carry icons and .desktop | built |
| package_install macos --stage-only: kyubi.icns staged | staged |
| kyubi-bin clippy | clean |
| Not run here | kyubi.exe icon (needs Windows rc.exe); the pages on a real install |
| Pre-existing, not this lane | test_data_folders: ontology.rs reads a repository folder directly |
