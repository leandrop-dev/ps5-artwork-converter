# PS5 Artwork Converter

A small app for Windows and Linux that turns your own pictures and music into PS5 home-screen
assets for homebrew titles.

- **Images:** pick a file or paste a link, frame it, and get `icon0.png`,
  `pic0.dds` and `pic1.dds`.
- **Music:** pick a track or paste a link, drag a block on the waveform to choose
  the part you want, preview the loop, and get `snd0.at9`.

The icon, background and looping music have been checked on a PS5.

## Download

Installers are on the [releases page](https://github.com/leandrop-dev/ps5-artwork-converter/releases):
a Windows setup file and a Linux AppImage. The AppImage is experimental: it is
built and started automatically, but has not been tried on a Linux desktop. Make
it executable with `chmod +x` before running it.

## Build

You need [Rust](https://rustup.rs) and [Node.js](https://nodejs.org). Windows
also needs the WebView2 runtime (included in Windows 11); Linux needs the
[Tauri system libraries](https://tauri.app/start/prerequisites/#linux).

```
npm install
npm run tauri dev      # run it
npm run tauri build    # installer, in target/release/bundle/nsis
```

For SoundCloud, YouTube and similar links, also install
[yt-dlp](https://github.com/yt-dlp/yt-dlp) (on Windows,
`winget install yt-dlp.yt-dlp`) and restart the app. Only download music you have the right to use.

## Putting the files on the console

1. Back up the title's current art and music.
2. Copy the new files into its `sce_sys` folder and `/user/appmeta/<title ID>`.
3. Set `pubtools.loudnessSnd0` in `sce_sys/param.json` (the app can do this on a
   copy you select, keeping a `.bak`).
4. Restart the console, which caches home-screen art.

## Output formats

| File | Format |
|---|---|
| `icon0.png` | 512×512 PNG |
| `pic0.dds`, `pic1.dds` | 3840×2160, BC7, single level |
| `snd0.at9` | ATRAC9, 48 kHz stereo, whole-file loop, at most 2 MiB, -28 LUFS |

The longest excerpt is about 87 seconds at 192 kb/s. These limits come from
community projects, not Sony documentation.

## Command line

```
cargo run --release -p ps5conv-spike -- audio <input> <out-dir> [--start S] [--length S] [--bitrate KBPS]
cargo run --release -p ps5conv-spike -- image <input> <out-dir> [--contain] [--rgba]
```

## Credits

Uses at9codec, an independent clean-room AT9 codec implementation written by
Slyfalco - https://github.com/Slyfalco/at9codec

## License

[MIT](LICENSE). Bundled dependencies keep their own licenses.

This project is not affiliated with or endorsed by Sony. PS5 and PlayStation are
trademarks of Sony Interactive Entertainment.
