# Packaging

Files the release workflow (`.github/workflows/release.yml`) puts into the release archives (#213).

- `icons/`: generated from `apps/ftar-gui/assets/icon.png` by `python3 tools/icons/make_icons.py`
  (needs Pillow). `ftar.ico` is embedded in `ftar-gui.exe` by `apps/ftar-gui/build.rs`;
  `ftar.icns` is the macOS app icon; `ftar.png` is the Linux icon.
- `macos/Info.plist`: the `ftar.app` bundle's property list; `@VERSION@` is replaced with the
  release version.
- `linux/ftar.desktop`: desktop entry. To install it for one user, from the unpacked archive:

  ```sh
  install -Dm755 ftar-gui ~/.local/bin/ftar-gui
  install -Dm644 ftar.desktop ~/.local/share/applications/ftar.desktop
  install -Dm644 ftar.png ~/.local/share/icons/hicolor/256x256/apps/ftar.png
  ```
