# Changelog

## 0.1.11 - Focus on enabling focus tracking

- Enabling focus tracking (DECSET 1004) reports the current focus at once, as other terminals do, so a program such as vim resumed from the background rechecks its files without waiting for the next focus change. From WezTerm #8325.
- The `simple_tempdir` blob store reuses a stored image that is still leased when the same content arrives again, where on Windows replacing it failed while a reader held it open. From WezTerm #7955.
- Leasing stored content by its id through `simple_tempdir` no longer deadlocks.
- Without the `images` feature, `wezterm-term` builds 61 crates where it built 67: `humansize`, `lru` and `miniz_oxide` come only with `images`, and `wezterm-color-types` and `wezterm-char-props` take `serde` only with `use_serde`.
- Takes in the terminal-core changes of WezTerm through commit c2c5f3e; its fix for the cursor during a rewrap (#8021) was already in 0.1.4.
- Builds without warnings on Rust 1.100, and is tested on macOS 15.

## 0.1.10 - Faster unicode and colored output

- Text in scripts other than ASCII is placed along a row without recording each character separately: a run keeps only its total width, its double-width cells and its multi-character graphemes, so mixed-script output parses about 13% faster.
- Escape sequences and control characters that follow one another are parsed in one pass instead of returning to the text scanner after each one.
- Text made only of ASCII skips UTF-8 validation.

## 0.1.9 - Faster colors

- A color or style sequence of the common shapes (one code, a 256-color or a 24-bit color) parses straight into its rendition, so colored output parses faster.

## 0.1.8 - Faster scrolling past a full scrollback

- A row recycled from the top of a full scrollback keeps its buffers, so plain output that keeps scrolling parses about 20% faster.

## 0.1.7 - One inflater with the image decoders

- wezterm-term inflates compressed kitty images with miniz_oxide 0.9, the version the png decoder uses, so a program that links both carries one copy.
- History compression uses lz4_flex 0.14 and the image cache lru 0.19; wezterm-term no longer depends on lazy_static.

## 0.1.6 - Faster text in mixed scripts

- Text in scripts other than Latin, such as Greek, Cyrillic, CJK and Hangul, and text that mixes them, parses faster: the width of each character standing alone comes from one table, and text runs are checked as UTF-8 with SIMD.
- A combining mark at the start of output joins the character before it only when the two form one grapheme, as they would in output that arrives whole; a soft hyphen or a mark after an elided character no longer joins the cell before it.

## 0.1.5 - Cursor after a resize with full history

- Narrowing a terminal whose history is full keeps the row the cursor is on, blank or not, so a shell prompt below a full-screen program returns to its own line, at column zero, after the terminal was resized while the program ran.

## 0.1.4 - Cursor after a resize

- A cursor at the start of its own line, such as a shell's below the last output or the one a full-screen program returns to, keeps its row and column when the terminal changes width, instead of moving up a row.

## 0.1.3 - Delete under the kitty protocol

- An unmodified Delete encodes as `CSI 3 ~` under the kitty keyboard protocol, as kitty sends it, instead of a backspace character.

## 0.1.2 - Compressed history and a byte bound

- `Terminal::compact_history` stores history rows well above the screen compressed, in blocks of 64 rows: about a third of the memory for text and colored output. A row read later inflates its block until the next compaction.
- A scrollback can be bounded by bytes as well as rows (`TerminalConfiguration::scrollback_bytes`); past it the oldest rows go first. `Screen::history_bytes` reports the memory the history holds.
- A line that mixes ASCII with other text prints its ASCII runs through the fast path.
- Output parses faster: a control sequence parses in one pass, text between sequences skips the state table, and characters that are a grapheme each (Latin, Greek, Cyrillic, kana, CJK, Hangul) are placed a run at a time without segmenting them. Colored text parses nearly twice as fast as in 0.1.1 and mixed Unicode about two and a half times as fast.
- Compressed history keeps its attributes compressed with its text, so colored history takes about half the memory it did. `compact_history_step` does the work a block at a time and `recompress_read_history` recompresses only the rows a read inflated.
- A row that scrolls in takes only the pen's background and reverse video, as in xterm, not its other attributes.
- `TerminalState::kitty_keyboard_flags` reports the kitty keyboard protocol flags a program pushed, and `input_types` re-exports the key event types that encode under them.

## 0.1.1 - Compact scrollback lines

- A line compressed into the scrollback keeps its text and attribute runs at their exact size.
- `wezterm-term` no longer enables `wezterm-surface`'s `appdata` feature, so its lines carry no appdata slot.
- `Line`'s `Debug` output leaves out the appdata slot.

## 0.1.0

- Initial release: WezTerm's terminal core (`wezterm-term` and the crates under it) as its own workspace, from WezTerm commit e68a8ec.
- Sixel, kitty graphics and iTerm2 images are behind the `images` feature, off by default; without it image sequences are parsed and ignored.
- With `images`, the `image` crate builds only its PNG, GIF, JPEG and WebP decoders, 18 crates where its defaults pull 71, including an AV1 encoder.
- Images from all three protocols share one memory limit, `TerminalConfiguration::image_memory_limit` (64 MiB by default): a new image detaches the oldest placements of other images until it fits, and one larger than the limit is refused. Kitty's store prunes to the same limit instead of a fixed 320 MB, and `image_memory()` reports what the images hold.
- The cache that shares a repeated image no longer keeps it alive once no cell shows it.
- iTerm2 images are decoded as they arrive, so the limit counts the pixels a renderer draws.
- Decoded pixels are `Arc<[u8]>`, so a renderer holds a frame without copying it; an in-place kitty frame edit copies only a frame something else still holds.
- An animation decodes at most 100 MB of frames; a longer one keeps its first frame.
- `CellAttributes::detach_image_data` removes the attachments that show one image.
- A kitty placement given only columns or only rows sets the other from the image's aspect ratio, as kitty does, where it kept the image's own height in pixels and stretched it.
- Key encoding lives in `wezterm_term::keys`, so the core no longer depends on termwiz.
- XTGETTCAP answers come from `TerminalConfiguration::termcap`, so an embedder reports the terminfo entry it advertises.
- `TerminalState::get_current_dir` returns the OSC 7 location as the program sent it.
- Replies to the program (device attributes, status reports, mouse reports) are written in full, on the thread that feeds the terminal, before `advance_bytes` returns; a terminal no longer starts a writer thread.
- A tab over blank cells leaves `\t` in the cell it began on, as xterm and VTE do, so copying a line gives its tabs back.
- A cell keeps at most 32 codepoints of a grapheme cluster, so a run of combining marks cannot grow one cell without bound.
- Runs of printable ASCII skip the escape parser and fill their cells in bulk.
- Synchronized output (DECSET 2026) is tracked: `synchronized_output()` answers whether the program has a frame open, DECRQM reports the mode, and RIS ends it.
- A combining mark that arrives in a later read than its base character joins that character, where it was dropped.
- `Screen::with_phys_lines` reads lines in order once the history ring wraps, where it read the wrong lines or panicked.
- `CellRef::str` and `CellRef::attrs` borrow from the line, not from the `CellRef`, so a caller can keep them while walking the line.
- `wezterm_term` re-exports `CursorShape` and `CursorVisibility`, the types of `CursorPosition`'s fields.
- `CellAttributes::set_image` and `attach_image` take an `ImageCell` by value, and `Rule::new` returns a boxed regex error.
- `vtparse` reports a missing `std`, `alloc` or `no_std` feature at compile time.
- `wezterm-term` builds 65 crates where WezTerm's builds 194, and adds about 0.8 MB to a release binary where WezTerm's adds 4.3 MB.
