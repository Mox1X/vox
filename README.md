# Vox

Vox is a Linux terminal companion for Ormancy Deck. It follows the player's current track and highlights synchronized lyrics from a local LRC file.

## Run

Start Ormancy Deck with its now-playing socket enabled. In a second terminal, start Vox.

```sh
ormancy-deck --now-playing-socket "$XDG_RUNTIME_DIR/ormancy-now.sock" ~/Music
cargo run --locked
```

Use `cargo run --locked -- --socket /path/to/now-playing.sock` to select a different socket or when `XDG_RUNTIME_DIR` is unavailable. The same player can also publish its spectrum socket. Press `q` or `Ctrl+C` to exit Vox.

For a track named `song.flac`, put `song.lrc` in the same directory. Save the file as UTF-8. Vox accepts a byte-order mark, CRLF or LF line endings, and multiple timestamps at the start of a line.

```lrc
[00:02.50]First line
[00:07.00][00:20.00]Repeated line
[00:25.00]
```

Timestamps use minutes and seconds with up to three fractional digits. An `[offset:+150]` tag moves the lyrics 150 ms earlier. A timestamp with blank text marks a pause in the lyrics. Lines with the same start time are highlighted together. Vox looks up the LRC file once for each new playback instance.

## Playback sync

Ormancy Deck supplies complete now-playing snapshots over a read-only Unix socket. Vox uses the last observed position, projects it forward for at most 250 ms while playing, and adopts each new position as it arrives. Paused playback uses the observed position directly. EOF clears the display and Vox retries the socket every second.

The core exposes a provider interface that takes track metadata and returns timed lyric lines. The supplied provider reads the neighboring LRC file. Timeline lookup is a binary search independent of the provider and the direction of playback seeks.

## Lyrics display

Vox centers the active phrase and wraps long lines to fit the window. Between adjacent phrases, emphasis fades over 180 ms and the viewport steps to the new phrase halfway through. Pausing or a detected seek settles the display on the current phrase.

Vox uses true color or a 256-color palette when advertised by the terminal. Pass `--transparent` to retain the terminal background with colored lyrics, or set `NO_COLOR=1` to use the terminal's colors with bold active lyrics.
