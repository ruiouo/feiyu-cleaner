# Feiyu Cleaner

A Windows disk cleaner for people who don't want to tinker. Open it and you see how much you can free up; press one button and it tells you what you actually got back. Built with React, TypeScript, Rust and Tauri.

[中文](README.zh-CN.md)

## What it does

Only the four things people actually run into. Every extra switch is one more chance to click the wrong thing.

- **Junk** — caches, temp files, logs. They come back on their own; your own files are never touched.
- **Deep clean** — scans a drive and sorts what takes up room into five sections (programs and games, moved elsewhere, large files, caches, photos and documents), so a whole program can go in one go.
- **Move** — relocates things to another drive to free space, leaving a pointer behind so programs still open, and you can move them back at any time.
- **Chat caches** — images and videos cached by WeChat and QQ. Your chat history stays.
- **Leftovers** — folders abandoned by uninstalled programs, plus old versions kept around by updates.
- **Trash** — deleted items wait here, so you can still take them back.

## About

A personal project: free, no ads, never goes online. Author: [ruiouo](https://github.com/ruiouo). If it freed up room for you, there is a coffee icon in the top-right corner — entirely optional, and every feature stays unlocked either way.

## Requirements

- Windows 10 or later.
- Node.js 20.19+ and npm.
- A Rust toolchain and the Tauri 2 prerequisites.

## Development

```bash
npm install
npm run dev
npm run build
npm run tauri dev
```

## Portable mode

Put `FeiyuCleaner.portable.json` next to the executable. When enabled, configuration, local data and WebView data are stored beside the executable instead of in the default user directory.

## Safety notes

- Windows Defender root, quarantine, definition updates, platform data and other protected Defender data are never scanned or deleted.
- Defender cleanup is limited to the rebuildable `LocalCopy` and `Support` directories.
- System32 cleanup is limited to the explicitly supported DirectX shader cache paths.
- Some files need administrator rights or a reboot, and may stay in the results as "not completed yet".
- Check what's selected before a permanent clean, and keep a backup of anything important.

## License

See [LICENSE](LICENSE).
