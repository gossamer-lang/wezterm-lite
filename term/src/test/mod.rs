//! Various tests of the terminal model and escape sequence
//! processing routines.

use super::*;
mod c0;
use bitflags::bitflags;
mod c1;
mod csi;
#[cfg(feature = "images")]
mod image;
// mod selection; FIXME: port to render layer
use crate::color::ColorPalette;
use k9::assert_equal as assert_eq;
use std::sync::{Arc, Mutex};
use wezterm_escape_parser::csi::{Edit, EraseInDisplay, EraseInLine};
use wezterm_escape_parser::{OneBased, OperatingSystemCommand, CSI};
use wezterm_surface::{CursorShape, CursorVisibility, SequenceNo, SEQ_ZERO};

#[derive(Debug)]
struct LocalClip {
    clip: Mutex<Option<String>>,
}

impl LocalClip {
    fn new() -> Self {
        Self {
            clip: Mutex::new(None),
        }
    }
}

impl Clipboard for LocalClip {
    fn set_contents(
        &self,
        _selection: ClipboardSelection,
        clip: Option<String>,
    ) -> anyhow::Result<()> {
        *self.clip.lock().unwrap() = clip;
        Ok(())
    }
}

struct TestTerm {
    term: Terminal,
}

#[derive(Debug)]
struct TestTermConfig {
    scrollback: usize,
    unicode_version: UnicodeVersion,
}
impl TerminalConfiguration for TestTermConfig {
    fn scrollback_size(&self) -> usize {
        self.scrollback
    }

    fn color_palette(&self) -> ColorPalette {
        ColorPalette::default()
    }

    fn enable_kitty_graphics(&self) -> bool {
        true
    }

    fn unicode_version(&self) -> UnicodeVersion {
        self.unicode_version.clone()
    }
}

impl TestTerm {
    fn new(height: usize, width: usize, scrollback: usize) -> Self {
        Self::with_unicode(height, width, scrollback, UnicodeVersion::new(9))
    }

    fn with_unicode(
        height: usize,
        width: usize,
        scrollback: usize,
        unicode_version: UnicodeVersion,
    ) -> Self {
        let _ = env_logger::Builder::new()
            .is_test(true)
            .filter_level(log::LevelFilter::Trace)
            .try_init();

        let mut term = Terminal::new(
            TerminalSize {
                rows: height,
                cols: width,
                pixel_width: width * 8,
                pixel_height: height * 16,
                dpi: 0,
            },
            Arc::new(TestTermConfig {
                scrollback,
                unicode_version,
            }),
            "WezTerm",
            "O_o",
            Box::new(Vec::new()),
        );
        let clip: Arc<dyn Clipboard> = Arc::new(LocalClip::new());
        term.set_clipboard(&clip);

        let mut term = Self { term };

        term.set_auto_wrap(true);

        term
    }

    fn print<B: AsRef<[u8]>>(&mut self, bytes: B) {
        self.term.advance_bytes(bytes);
    }

    fn set_mode(&mut self, mode: &str, enable: bool) {
        self.print(CSI);
        self.print(mode);
        self.print(if enable { b"h" } else { b"l" });
    }

    fn set_auto_wrap(&mut self, enable: bool) {
        self.set_mode("?7", enable);
    }

    fn set_left_and_right_margins(&mut self, left: usize, right: usize) {
        self.print(CSI);
        self.print(format!("{};{}s", left + 1, right + 1));
    }

    fn set_scroll_region(&mut self, top: usize, bottom: usize) {
        self.print(CSI);
        self.print(format!("{};{}r", top + 1, bottom + 1));
    }

    fn delete_lines(&mut self, n: isize) {
        self.print(CSI);
        self.print(format!("{}M", n));
    }

    fn cup(&mut self, col: isize, row: isize) {
        self.print(CSI);
        self.print(format!("{};{}H", row + 1, col + 1));
    }

    fn hvp(&mut self, col: isize, row: isize) {
        self.print(CSI);
        self.print(format!("{};{}f", row + 1, col + 1));
    }

    fn erase_in_display(&mut self, erase: EraseInDisplay) {
        let csi = CSI::Edit(Edit::EraseInDisplay(erase));
        self.print(format!("{}", csi));
    }

    fn erase_in_line(&mut self, erase: EraseInLine) {
        let csi = CSI::Edit(Edit::EraseInLine(erase));
        self.print(format!("{}", csi));
    }

    fn hyperlink(&mut self, link: &Arc<Hyperlink>) {
        let osc = OperatingSystemCommand::SetHyperlink(Some(link.as_ref().clone()));
        self.print(format!("{}", osc));
    }

    fn hyperlink_off(&mut self) {
        self.print("\x1b]8;;\x1b\\");
    }

    fn soft_reset(&mut self) {
        self.print(CSI);
        self.print("!p");
    }

    fn assert_cursor_pos(&self, x: usize, y: i64, reason: Option<&str>, seqno: Option<SequenceNo>) {
        let cursor = self.cursor_pos();
        let expect = CursorPosition {
            x,
            y,
            shape: CursorShape::Default,
            visibility: CursorVisibility::Visible,
            seqno: seqno.unwrap_or_else(|| self.current_seqno()),
        };
        assert_eq!(
            cursor, expect,
            "actual cursor (left) didn't match expected cursor (right) reason={:?}",
            reason
        );
    }

    fn assert_dirty_lines(&self, seqno: SequenceNo, expected: &[usize], reason: Option<&str>) {
        let mut seqs = vec![];
        let mut dirty_indices = vec![];

        self.screen().for_each_phys_line(|i, line| {
            seqs.push(line.current_seqno());
            if line.changed_since(seqno) {
                dirty_indices.push(i);
            }
        });
        assert_eq!(
            &dirty_indices, &expected,
            "actual dirty lines (left) didn't match expected dirty \
             lines (right) reason={:?}. threshold seq: {} seqs: {:?}",
            reason, seqno, seqs
        );
    }
}

impl Deref for TestTerm {
    type Target = Terminal;

    fn deref(&self) -> &Terminal {
        &self.term
    }
}

impl DerefMut for TestTerm {
    fn deref_mut(&mut self) -> &mut Terminal {
        &mut self.term
    }
}

/// Asserts that both line slices match according to the
/// selected flags.
fn assert_lines_equal(
    file: &str,
    line_no: u32,
    lines: &[Line],
    expect_lines: &[Line],
    compare: Compare,
) {
    let mut expect_iter = expect_lines.iter();

    println!("actual_lines:");
    for line in lines {
        println!("[{}]", line.as_str());
    }
    println!("expect_lines");
    for line in expect_lines {
        println!("[{}]", line.as_str());
    }

    for (idx, line) in lines.iter().enumerate() {
        let expect = match expect_iter.next() {
            Some(e) => e,
            None => break,
        };

        if compare.contains(Compare::ATTRS) {
            let line_attrs: Vec<_> = line.visible_cells().map(|c| c.attrs().clone()).collect();
            let expect_attrs: Vec<_> = expect.visible_cells().map(|c| c.attrs().clone()).collect();
            assert_eq!(
                expect_attrs,
                line_attrs,
                "{}:{}: line {} `{}` attrs didn't match (left=expected, right=actual)",
                file,
                line_no,
                idx,
                line.as_str()
            );
        }
        if compare.contains(Compare::TEXT) {
            let line_str = line.as_str();
            let expect_str = expect.as_str();
            assert_eq!(
                line_str,
                expect_str,
                "{}:{}: line {} text didn't match '{}' vs '{}'",
                file,
                line_no,
                idx,
                line_str.escape_default(),
                expect_str.escape_default()
            );
        }
    }

    assert_eq!(
        lines.len(),
        expect_lines.len(),
        "{}:{}: expectation has wrong number of lines",
        file,
        line_no
    );
}

bitflags! {
    struct Compare : u8{
        const TEXT = 1;
        const ATTRS = 2;
        const DIRTY = 4;
    }
}

fn print_all_lines(term: &Terminal) {
    let screen = term.screen();

    println!("whole screen contents are:");
    screen.for_each_phys_line(|_, line| {
        println!("[{}]", line.as_str());
    });
}

fn print_visible_lines(term: &Terminal) {
    let screen = term.screen();

    println!("screen contents are:");
    for line in screen.visible_lines().iter() {
        println!("[{}]", line.as_str());
    }
}

/// Asserts that the visible lines of the terminal have the
/// same character contents as the expected lines.
/// The other cell attributes are not compared; this is
/// a convenience for writing visually understandable tests.
fn assert_visible_contents(term: &Terminal, file: &str, line: u32, expect_lines: &[&str]) {
    print_visible_lines(term);
    let screen = term.screen();

    let expect: Vec<Line> = expect_lines.iter().map(|s| (*s).into()).collect();

    assert_lines_equal(file, line, &screen.visible_lines(), &expect, Compare::TEXT);
}

fn assert_all_contents(term: &Terminal, file: &str, line: u32, expect_lines: &[&str]) {
    print_all_lines(term);
    let screen = term.screen();

    let expect: Vec<Line> = expect_lines.iter().map(|s| (*s).into()).collect();

    assert_lines_equal(file, line, &screen.all_lines(), &expect, Compare::TEXT);
}

#[test]
fn test_semantic_1539() {
    use wezterm_escape_parser::osc::FinalTermSemanticPrompt;
    let mut term = TestTerm::new(5, 10, 0);
    term.print(format!(
        "{}prompt\r\nwoot",
        OperatingSystemCommand::FinalTermSemanticPrompt(
            FinalTermSemanticPrompt::MarkEndOfPromptAndStartOfInputUntilEndOfLine
        )
    ));

    assert_visible_contents(&term, file!(), line!(), &["prompt", "woot", "", "", ""]);

    k9::snapshot!(
        term.get_semantic_zones().unwrap(),
        "
[
    SemanticZone {
        start_y: 0,
        start_x: 0,
        end_y: 0,
        end_x: 5,
        semantic_type: Input,
    },
    SemanticZone {
        start_y: 1,
        start_x: 0,
        end_y: 1,
        end_x: 3,
        semantic_type: Output,
    },
]
"
    );
}

#[test]
fn test_semantic() {
    use wezterm_escape_parser::osc::FinalTermSemanticPrompt;
    let mut term = TestTerm::new(5, 10, 0);
    term.print("hello");
    term.print(format!(
        "{}",
        OperatingSystemCommand::FinalTermSemanticPrompt(FinalTermSemanticPrompt::FreshLine)
    ));
    term.print("there");

    assert_visible_contents(&term, file!(), line!(), &["hello", "there", "", "", ""]);

    term.cup(0, 2);
    term.print(format!(
        "{}",
        OperatingSystemCommand::FinalTermSemanticPrompt(FinalTermSemanticPrompt::FreshLine)
    ));
    term.print("three");
    assert_visible_contents(
        &term,
        file!(),
        line!(),
        &["hello", "there", "three", "", ""],
    );

    k9::snapshot!(
        term.get_semantic_zones().unwrap(),
        "
[
    SemanticZone {
        start_y: 0,
        start_x: 0,
        end_y: 2,
        end_x: 4,
        semantic_type: Output,
    },
]
"
    );

    term.print(format!(
        "{}",
        OperatingSystemCommand::FinalTermSemanticPrompt(
            FinalTermSemanticPrompt::FreshLineAndStartPrompt {
                aid: None,
                cl: None
            }
        )
    ));
    term.print("> ");
    term.print(format!(
        "{}",
        OperatingSystemCommand::FinalTermSemanticPrompt(
            FinalTermSemanticPrompt::MarkEndOfPromptAndStartOfInputUntilNextMarker
        )
    ));
    term.print("ls -l\r\n");
    term.print(format!(
        "{}",
        OperatingSystemCommand::FinalTermSemanticPrompt(
            FinalTermSemanticPrompt::MarkEndOfInputAndStartOfOutput { aid: None }
        )
    ));
    term.print("some file");

    let output = CellAttributes::default();
    let mut input = CellAttributes::default();
    input.set_semantic_type(SemanticType::Input);

    let mut prompt_line = Line::from_text("> ls -l", &output, SEQ_ZERO, None);
    for i in 0..2 {
        prompt_line.cells_mut()[i]
            .attrs_mut()
            .set_semantic_type(SemanticType::Prompt);
    }
    for i in 2..7 {
        prompt_line.cells_mut()[i]
            .attrs_mut()
            .set_semantic_type(SemanticType::Input);
    }

    k9::snapshot!(
        term.get_semantic_zones().unwrap(),
        "
[
    SemanticZone {
        start_y: 0,
        start_x: 0,
        end_y: 2,
        end_x: 4,
        semantic_type: Output,
    },
    SemanticZone {
        start_y: 3,
        start_x: 0,
        end_y: 3,
        end_x: 1,
        semantic_type: Prompt,
    },
    SemanticZone {
        start_y: 3,
        start_x: 2,
        end_y: 3,
        end_x: 6,
        semantic_type: Input,
    },
    SemanticZone {
        start_y: 4,
        start_x: 0,
        end_y: 4,
        end_x: 8,
        semantic_type: Output,
    },
]
"
    );

    assert_lines_equal(
        file!(),
        line!(),
        &term.screen().visible_lines(),
        &[
            Line::from_text("hello", &output, SEQ_ZERO, None),
            Line::from_text("there", &output, SEQ_ZERO, None),
            Line::from_text("three", &output, SEQ_ZERO, None),
            prompt_line,
            Line::from_text("some file", &output, SEQ_ZERO, None),
        ],
        Compare::TEXT | Compare::ATTRS,
    );
}

#[test]
fn issue_1161() {
    let mut term = TestTerm::new(1, 5, 0);
    term.print("x\u{3000}x");
    assert_visible_contents(
        &term,
        file!(),
        line!(),
        &[
            // U+3000 is ideographic space, a double-width space
            "x\u{3000}x",
        ],
    );
}

#[test]
fn basic_output() {
    let mut term = TestTerm::new(5, 10, 0);

    term.cup(1, 1);

    term.set_auto_wrap(false);
    term.print("hello, world!");
    assert_visible_contents(&term, file!(), line!(), &["", " hello, w!", "", "", ""]);

    term.set_auto_wrap(true);
    term.erase_in_display(EraseInDisplay::EraseToStartOfDisplay);
    term.cup(1, 1);
    term.print("hello, world!");
    assert_visible_contents(&term, file!(), line!(), &["", " hello, wo", "rld!", "", ""]);

    term.erase_in_display(EraseInDisplay::EraseToStartOfDisplay);
    assert_visible_contents(
        &term,
        file!(),
        line!(),
        &["", "          ", "     ", "", ""],
    );

    term.cup(0, 2);
    term.print("woot");
    term.cup(2, 2);
    term.erase_in_line(EraseInLine::EraseToEndOfLine);
    assert_visible_contents(&term, file!(), line!(), &["", "          ", "wo", "", ""]);

    term.erase_in_line(EraseInLine::EraseToStartOfLine);
    assert_visible_contents(&term, file!(), line!(), &["", "          ", "   ", "", ""]);
}

/// Ensure that we dirty lines as the cursor is moved around, otherwise
/// the renderer won't draw the cursor in the right place
#[test]
fn cursor_movement_damage() {
    let mut term = TestTerm::new(2, 3, 0);

    let seqno = term.current_seqno();
    term.print("fooo.");
    assert_visible_contents(&term, file!(), line!(), &["foo", "o."]);
    term.assert_cursor_pos(2, 1, None, None);
    term.assert_dirty_lines(seqno, &[0, 1], None);

    term.cup(0, 1);

    let seqno = term.current_seqno();
    term.print("\x08");
    term.assert_cursor_pos(0, 1, Some("BS doesn't change the line"), Some(seqno));
    // Since we didn't move, the line isn't dirty
    term.assert_dirty_lines(seqno, &[], None);

    let seqno = term.current_seqno();
    term.cup(0, 0);
    term.assert_dirty_lines(
        seqno,
        &[],
        Some("cursor movement no longer dirties old and new lines"),
    );
    term.assert_cursor_pos(0, 0, None, None);
}
const NUM_COLS: usize = 3;

#[test]
fn scroll_up_within_left_and_right_margins() {
    let ones = "1".repeat(NUM_COLS);
    let twos = "2".repeat(NUM_COLS);
    let threes = "3".repeat(NUM_COLS);
    let fours = "4".repeat(NUM_COLS + 2);
    let fives = "5".repeat(NUM_COLS);

    let mut term = TestTerm::new(5, NUM_COLS + 2, 0);

    term.print(&ones);
    term.print("\r\n");
    term.print(&twos);
    term.print("\r\n");
    term.print(&threes);
    term.print("\r\n");
    term.print(&fours);
    term.print("\r\n");
    term.print(&fives);

    assert_visible_contents(
        &term,
        file!(),
        line!(),
        &["111", "222", "333", "44444", "555"],
    );

    term.set_mode("?69", true); // allow left/right margins to be set
    term.set_left_and_right_margins(1, NUM_COLS + 1);
    term.set_scroll_region(2, 4);
    term.cup(1, 4);
    term.print("\n");
    assert_visible_contents(
        &term,
        file!(),
        line!(),
        &[
            "111",
            "222",
            &format!("3{}", "4".repeat(NUM_COLS + 1)),
            &format!("4{}", "5".repeat(NUM_COLS - 1)),
            &format!("5{}", " ".repeat(NUM_COLS - 1)),
        ],
    );
}

#[test]
fn scroll_down_within_left_and_right_margins() {
    let ones = "1".repeat(NUM_COLS);
    let twos = "2".repeat(NUM_COLS);
    let threes = "3".repeat(NUM_COLS);
    let fours = "4".repeat(NUM_COLS + 2);
    let fives = "5".repeat(NUM_COLS);

    let mut term = TestTerm::new(5, NUM_COLS + 2, 0);

    term.print(&ones);
    term.print("\r\n");
    term.print(&twos);
    term.print("\r\n");
    term.print(&threes);
    term.print("\r\n");
    term.print(&fours);
    term.print("\r\n");
    term.print(&fives);

    assert_visible_contents(
        &term,
        file!(),
        line!(),
        &["111", "222", "333", "44444", "555"],
    );

    term.set_mode("?69", true); // allow left/right margins to be set
    term.set_left_and_right_margins(1, NUM_COLS + 1);
    term.set_scroll_region(2, 5);
    term.cup(1, 2);

    // IL: Insert Line
    term.print(CSI);
    term.print("L");

    assert_visible_contents(
        &term,
        file!(),
        line!(),
        &[
            "111",
            "222",
            &format!("3{}", " ".repeat(NUM_COLS - 1)),
            &format!("4{}", "3".repeat(NUM_COLS - 1)),
            &format!("5{}", "4".repeat(NUM_COLS + 1)),
        ],
    );
}

/// Replicates a bug I initially found via:
/// $ vim
/// :help
/// PageDown
#[test]
fn test_delete_lines() {
    let mut term = TestTerm::new(5, 3, 0);

    let seqno = term.current_seqno();
    term.print("111\r\n222\r\n333\r\n444\r\n555");
    assert_visible_contents(
        &term,
        file!(),
        line!(),
        &["111", "222", "333", "444", "555"],
    );
    term.assert_dirty_lines(seqno, &[0, 1, 2, 3, 4], None);
    term.cup(0, 1);

    let seqno = term.current_seqno();
    term.assert_dirty_lines(seqno, &[], None);
    term.delete_lines(2);
    assert_visible_contents(&term, file!(), line!(), &["111", "444", "555", "", ""]);
    term.assert_dirty_lines(seqno, &[1, 2, 3, 4], None);

    term.cup(0, 3);
    term.print("aaa\r\nbbb");
    term.cup(0, 1);

    let seqno = term.current_seqno();
    assert_visible_contents(
        &term,
        file!(),
        line!(),
        &["111", "444", "555", "aaa", "bbb"],
    );

    // test with a scroll region smaller than the screen
    term.set_scroll_region(1, 3);
    term.cup(0, 1);
    print_all_lines(&term);
    term.delete_lines(2);

    assert_visible_contents(&term, file!(), line!(), &["111", "aaa", "", "", "bbb"]);
    term.assert_dirty_lines(seqno, &[1, 2, 3], None);

    // expand the scroll region to fill the screen
    term.set_scroll_region(0, 4);

    let seqno = term.current_seqno();
    print_all_lines(&term);
    term.delete_lines(1);

    assert_visible_contents(&term, file!(), line!(), &["aaa", "", "", "bbb", ""]);
    term.assert_dirty_lines(seqno, &[4], None);
}

/// Test DEC Special Graphics character set.
#[test]
fn test_dec_special_graphics() {
    let mut term = TestTerm::new(2, 50, 0);

    term.print("\u{1b}(0ABCabcdefghijklmnopqrstuvwxyzDEF\r\n\u{1b}(Bhello");
    assert_visible_contents(
        &term,
        file!(),
        line!(),
        &["ABC▒␉␌␍␊°±␤␋┘┐┌└┼⎺⎻─⎼⎽├┤┴┬│≤≥DEF", "hello"],
    );

    term = TestTerm::new(2, 50, 0);
    term.print("\u{1b})0\u{0e}SO-ABCabcdefghijklmnopqrstuvwxyzDEF\r\n\u{0f}SI-hello");
    assert_visible_contents(
        &term,
        file!(),
        line!(),
        &["SO-ABC▒␉␌␍␊°±␤␋┘┐┌└┼⎺⎻─⎼⎽├┤┴┬│≤≥DEF", "SI-hello"],
    );
}

/// Test double-width / double-height sequences.
#[test]
fn test_dec_double_width() {
    let mut term = TestTerm::new(4, 50, 0);

    term.print("\u{1b}#3line1\r\nline2\u{1b}#4\r\nli\u{1b}#6ne3\r\n\u{1b}#5line4");
    assert_visible_contents(
        &term,
        file!(),
        line!(),
        &["line1", "line2", "line3", "line4"],
    );

    let lines = term.screen().visible_lines();
    assert!(lines[0].is_double_height_top());
    assert!(lines[1].is_double_height_bottom());
    assert!(lines[2].is_double_width());
    assert!(lines[3].is_single_width());
}

/// This test skips over an edge case with cursor positioning,
/// while sizing down, but tries to trip over the same edge
/// case while sizing back up again
#[test]
fn test_resize_2162_by_2_then_up_1() {
    let num_lines = 4;
    let num_cols = 20;

    let mut term = TestTerm::new(num_lines, num_cols, 0);
    term.print("some long long text");
    assert_visible_contents(
        &term,
        file!(),
        line!(),
        &["some long long text", "", "", ""],
    );
    term.assert_cursor_pos(19, 0, None, Some(0));
    term.resize(TerminalSize {
        rows: num_lines,
        cols: num_cols - 2,
        pixel_width: 0,
        pixel_height: 0,
        dpi: 0,
    });
    assert_visible_contents(
        &term,
        file!(),
        line!(),
        &["some long long tex", "t", "", ""],
    );
    eprintln!("check cursor pos 2");
    term.assert_cursor_pos(1, 1, None, Some(6));
    term.resize(TerminalSize {
        rows: num_lines - 1,
        cols: num_cols,
        pixel_width: 0,
        pixel_height: 0,
        dpi: 0,
    });
    assert_visible_contents(&term, file!(), line!(), &["some long long text", "", ""]);
    eprintln!("check cursor pos 3");
    term.assert_cursor_pos(19, 0, None, Some(7));
    term.resize(TerminalSize {
        rows: num_lines,
        cols: num_cols,
        pixel_width: 0,
        pixel_height: 0,
        dpi: 0,
    });
    assert_visible_contents(
        &term,
        file!(),
        line!(),
        &["some long long text", "", "", ""],
    );
    eprintln!("check cursor pos 3");
    term.assert_cursor_pos(19, 0, None, Some(8));
}

/// This test skips over an edge case with cursor positioning,
/// so it passes even ahead of a fix for issue 2162.
#[test]
fn test_resize_2162_by_2() {
    let num_lines = 4;
    let num_cols = 20;

    let mut term = TestTerm::new(num_lines, num_cols, 0);
    term.print("some long long text");
    assert_visible_contents(
        &term,
        file!(),
        line!(),
        &["some long long text", "", "", ""],
    );
    term.assert_cursor_pos(19, 0, None, Some(0));
    term.resize(TerminalSize {
        rows: num_lines,
        cols: num_cols - 2,
        pixel_width: 0,
        pixel_height: 0,
        dpi: 0,
    });
    assert_visible_contents(
        &term,
        file!(),
        line!(),
        &["some long long tex", "t", "", ""],
    );
    eprintln!("check cursor pos 2");
    term.assert_cursor_pos(1, 1, None, Some(6));
    term.resize(TerminalSize {
        rows: num_lines,
        cols: num_cols,
        pixel_width: 0,
        pixel_height: 0,
        dpi: 0,
    });
    assert_visible_contents(
        &term,
        file!(),
        line!(),
        &["some long long text", "", "", ""],
    );
    eprintln!("check cursor pos 3");
    term.assert_cursor_pos(19, 0, None, Some(7));
}

/// This case tickles an edge case where the cursor ends
/// up drifting away from where the line wraps and ends up
/// in the wrong place
#[test]
fn test_resize_2162() {
    let num_lines = 4;
    let num_cols = 20;

    let mut term = TestTerm::new(num_lines, num_cols, 0);
    term.print("some long long text");
    assert_visible_contents(
        &term,
        file!(),
        line!(),
        &["some long long text", "", "", ""],
    );
    term.assert_cursor_pos(19, 0, None, Some(0));
    term.resize(TerminalSize {
        rows: num_lines,
        cols: num_cols - 1,
        pixel_width: 0,
        pixel_height: 0,
        dpi: 0,
    });
    assert_visible_contents(
        &term,
        file!(),
        line!(),
        &["some long long text", "", "", ""],
    );
    eprintln!("check cursor pos 2");
    term.assert_cursor_pos(19, 0, None, Some(6));
    term.resize(TerminalSize {
        rows: num_lines,
        cols: num_cols,
        pixel_width: 0,
        pixel_height: 0,
        dpi: 0,
    });
    assert_visible_contents(
        &term,
        file!(),
        line!(),
        &["some long long text", "", "", ""],
    );
    eprintln!("check cursor pos 3");
    term.assert_cursor_pos(19, 0, None, Some(7));
}

#[test]
fn a_cursor_at_the_start_of_its_own_line_keeps_its_row_across_a_resize() {
    for cols in [8, 12] {
        let mut term = TestTerm::new(4, 10, 0);
        term.print("one\r\ntwo\r\n");
        term.resize(TerminalSize {
            rows: 4,
            cols,
            pixel_width: 0,
            pixel_height: 0,
            dpi: 0,
        });
        term.assert_cursor_pos(0, 2, Some(&format!("resized to {cols} columns")), None);
    }
}

#[test]
fn leaving_the_alternate_screen_after_a_resize_restores_the_prompt_position() {
    let mut term = TestTerm::new(4, 10, 0);
    term.print("one\r\ntwo\r\n");
    term.print("\x1b[?1049h\x1b[3;4Hfull screen");
    for cols in [8, 10] {
        term.resize(TerminalSize {
            rows: 4,
            cols,
            pixel_width: 0,
            pixel_height: 0,
            dpi: 0,
        });
    }
    term.print("\x1b[?1049l");
    term.assert_cursor_pos(0, 2, None, None);
}

#[test]
fn leaving_the_alternate_screen_after_resizes_with_full_history_restores_the_prompt_position() {
    let size = |cols| TerminalSize {
        rows: 4,
        cols,
        pixel_width: 0,
        pixel_height: 0,
        dpi: 0,
    };
    for widths in [&[6][..], &[5, 10]] {
        let mut term = TestTerm::new(4, 10, 3);
        for row in ["one", "two two", "three", "four four"] {
            term.print(format!("{row}\r\n"));
        }
        term.print("$ run\r\n\x1b[?1049h\x1b[2J\x1b[3;4Hfull screen");
        for &cols in widths {
            term.resize(size(cols));
        }
        term.print("\x1b[?1049l");
        let cursor = term.cursor_pos();
        let lines = term.screen().visible_lines();
        let reason = format!("resized to {widths:?}");
        assert_eq!(cursor.x, 0, "{reason}");
        assert_eq!(lines[cursor.y as usize].as_str().trim_end(), "", "{reason}");
        assert_eq!(
            lines[cursor.y as usize - 1].as_str().trim_end(),
            "$ run",
            "{reason}"
        );
    }
}

/// Test the behavior of wrapped lines when we resize the terminal
/// wider and then narrower.
#[test]
fn test_resize_wrap() {
    const LINES: usize = 8;
    let mut term = TestTerm::new(LINES, 4, 0);
    term.print("111\r\n2222aa\r\n333\r\n");
    assert_visible_contents(
        &term,
        file!(),
        line!(),
        &["111", "2222", "aa", "333", "", "", "", ""],
    );
    term.resize(TerminalSize {
        rows: LINES,
        cols: 5,
        pixel_width: 0,
        pixel_height: 0,
        dpi: 0,
    });
    assert_visible_contents(
        &term,
        file!(),
        line!(),
        &["111", "2222a", "a", "333", "", "", "", ""],
    );
    term.resize(TerminalSize {
        rows: LINES,
        cols: 6,
        pixel_width: 0,
        pixel_height: 0,
        dpi: 0,
    });
    assert_visible_contents(
        &term,
        file!(),
        line!(),
        &["111", "2222aa", "333", "", "", "", "", ""],
    );
    term.resize(TerminalSize {
        rows: LINES,
        cols: 7,
        pixel_width: 0,
        pixel_height: 0,
        dpi: 0,
    });
    assert_visible_contents(
        &term,
        file!(),
        line!(),
        &["111", "2222aa", "333", "", "", "", "", ""],
    );
    term.resize(TerminalSize {
        rows: LINES,
        cols: 8,
        ..Default::default()
    });
    assert_visible_contents(
        &term,
        file!(),
        line!(),
        &["111", "2222aa", "333", "", "", "", "", ""],
    );

    // Resize smaller again
    term.resize(TerminalSize {
        rows: LINES,
        cols: 7,
        ..Default::default()
    });
    assert_visible_contents(
        &term,
        file!(),
        line!(),
        &["111", "2222aa", "333", "", "", "", "", ""],
    );
    term.resize(TerminalSize {
        rows: LINES,
        cols: 6,
        ..Default::default()
    });
    assert_visible_contents(
        &term,
        file!(),
        line!(),
        &["111", "2222aa", "333", "", "", "", "", ""],
    );
    term.resize(TerminalSize {
        rows: LINES,
        cols: 5,
        ..Default::default()
    });
    assert_visible_contents(
        &term,
        file!(),
        line!(),
        &["111", "2222a", "a", "333", "", "", "", ""],
    );
    term.resize(TerminalSize {
        rows: LINES,
        cols: 4,
        ..Default::default()
    });
    assert_visible_contents(
        &term,
        file!(),
        line!(),
        &["111", "2222", "aa", "333", "", "", "", ""],
    );
}

#[test]
fn test_resize_wrap_issue_971() {
    const LINES: usize = 4;
    let mut term = TestTerm::new(LINES, 4, 0);
    term.print("====\r\nSS\r\n");
    assert_visible_contents(&term, file!(), line!(), &["====", "SS", "", ""]);
    term.resize(TerminalSize {
        rows: LINES,
        cols: 6,
        ..Default::default()
    });
    assert_visible_contents(&term, file!(), line!(), &["====", "SS", "", ""]);
}

#[test]
fn test_resize_wrap_sgc_issue_978() {
    const LINES: usize = 4;
    let mut term = TestTerm::new(LINES, 4, 0);
    term.print("\u{1b}(0qqqq\u{1b}(B\r\nSS\r\n");
    assert_visible_contents(&term, file!(), line!(), &["────", "SS", "", ""]);
    term.resize(TerminalSize {
        rows: LINES,
        cols: 6,
        ..Default::default()
    });
    assert_visible_contents(&term, file!(), line!(), &["────", "SS", "", ""]);
}

#[test]
fn test_resize_wrap_dectcm_issue_978() {
    const LINES: usize = 4;
    let mut term = TestTerm::new(LINES, 4, 0);
    term.print("\u{1b}[?25l====\u{1b}[?25h\r\nSS\r\n");
    assert_visible_contents(&term, file!(), line!(), &["====", "SS", "", ""]);
    term.resize(TerminalSize {
        rows: LINES,
        cols: 6,
        ..Default::default()
    });
    assert_visible_contents(&term, file!(), line!(), &["====", "SS", "", ""]);
}

#[test]
fn test_resize_wrap_escape_code_issue_978() {
    const LINES: usize = 4;
    let mut term = TestTerm::new(LINES, 4, 0);
    term.print("====\u{1b}[0m\r\nSS\r\n");
    assert_visible_contents(&term, file!(), line!(), &["====", "SS", "", ""]);
    term.resize(TerminalSize {
        rows: LINES,
        cols: 6,
        ..Default::default()
    });
    assert_visible_contents(&term, file!(), line!(), &["====", "SS", "", ""]);
}

#[test]
fn test_scrollup() {
    let mut term = TestTerm::new(2, 1, 4);
    term.print("1\n");
    assert_all_contents(&term, file!(), line!(), &["1", ""]);
    assert_eq!(term.screen().visible_row_to_stable_row(0), 0);

    term.print("2\n");
    assert_all_contents(&term, file!(), line!(), &["1", "2", ""]);
    assert_eq!(term.screen().visible_row_to_stable_row(0), 1);

    term.print("3\n");
    assert_all_contents(&term, file!(), line!(), &["1", "2", "3", ""]);
    assert_eq!(term.screen().visible_row_to_stable_row(0), 2);

    term.print("4\n");
    assert_all_contents(&term, file!(), line!(), &["1", "2", "3", "4", ""]);
    assert_eq!(term.screen().visible_row_to_stable_row(0), 3);

    term.print("5\n");
    assert_all_contents(&term, file!(), line!(), &["1", "2", "3", "4", "5", ""]);
    assert_eq!(term.screen().visible_row_to_stable_row(0), 4);

    term.print("6\n");
    assert_all_contents(&term, file!(), line!(), &["2", "3", "4", "5", "6", ""]);
    assert_eq!(term.screen().visible_row_to_stable_row(0), 5);

    term.print("7\n");
    assert_all_contents(&term, file!(), line!(), &["3", "4", "5", "6", "7", ""]);
    assert_eq!(term.screen().visible_row_to_stable_row(0), 6);

    term.print("8\n");
    assert_all_contents(&term, file!(), line!(), &["4", "5", "6", "7", "8", ""]);
    assert_eq!(term.screen().visible_row_to_stable_row(0), 7);
}

#[test]
fn test_ri() {
    let mut term = TestTerm::new(3, 1, 10);
    term.print("1\n\u{8d}\n");
    assert_all_contents(&term, file!(), line!(), &["1", "", ""]);
}

#[test]
fn test_scroll_margins() {
    let mut term = TestTerm::new(3, 1, 10);
    term.print("1\n2\n3\n4\n");
    assert_all_contents(&term, file!(), line!(), &["1", "2", "3", "4", ""]);

    let margins = CSI::Cursor(wezterm_escape_parser::csi::Cursor::SetTopAndBottomMargins {
        top: OneBased::new(1),
        bottom: OneBased::new(2),
    });
    term.print(format!("{}", margins));

    term.print("z\n");
    assert_all_contents(&term, file!(), line!(), &["1", "2", "z", "4", ""]);

    term.print("a\n");
    assert_all_contents(&term, file!(), line!(), &["1", "2", "z", "a", "", ""]);

    term.cup(0, 1);
    term.print("W\n");
    assert_all_contents(&term, file!(), line!(), &["1", "2", "z", "a", "W", "", ""]);
}

#[test]
fn test_emoji_with_modifier() {
    let waving_hand = "\u{1f44b}";
    let waving_hand_dark_tone = "\u{1f44b}\u{1f3ff}";

    let mut term = TestTerm::new(3, 5, 0);
    term.print(waving_hand);
    term.print("\r\n");
    term.print(waving_hand_dark_tone);

    assert_all_contents(
        &term,
        file!(),
        line!(),
        &[waving_hand, waving_hand_dark_tone, ""],
    );
}

#[test]
fn test_1573() {
    let sequence = "\u{1112}\u{1161}\u{11ab}";

    let mut term = TestTerm::new(2, 5, 0);
    term.print(sequence);
    term.print("\r\n");

    assert_all_contents(&term, file!(), line!(), &[sequence, ""]);

    use unicode_normalization::UnicodeNormalization;
    let recomposed: String = sequence.nfc().collect();
    assert_eq!(recomposed, "\u{d55c}");

    use finl_unicode::grapheme_clusters::Graphemes;
    let graphemes: Vec<_> = Graphemes::new(sequence).collect();
    assert_eq!(graphemes, vec![sequence]);
}

#[test]
fn test_region_scroll() {
    let mut term = TestTerm::new(5, 1, 10);
    term.print("1\n2\n3\n4\n5");

    // Test scroll region that doesn't start on first row, scrollback not used
    term.set_scroll_region(1, 2);
    term.cup(0, 2);
    let seqno = term.current_seqno();
    term.print("\na");
    assert_all_contents(&term, file!(), line!(), &["1", "3", "a", "4", "5"]);
    term.assert_dirty_lines(seqno, &[1, 2], None);
    assert_eq!(term.screen().visible_row_to_stable_row(0), 0);
    assert_eq!(term.screen().visible_row_to_stable_row(4), 4);

    // Scroll region starting on first row, but is smaller than screen (see #6099)
    //  Scrollback will be used, which means lines below the scroll region
    //  have their stable index invalidated, and so need to be marked dirty
    term.set_scroll_region(0, 1);
    term.cup(0, 1);
    let seqno = term.current_seqno();
    term.print("\nb");
    assert_all_contents(&term, file!(), line!(), &["1", "3", "b", "a", "4", "5"]);
    term.assert_dirty_lines(seqno, &[2, 3, 4, 5], None);
    assert_eq!(term.screen().visible_row_to_stable_row(0), 1);
    assert_eq!(term.screen().visible_row_to_stable_row(4), 5);

    // Test deletion of more lines than exist in scroll region
    term.cup(0, 1);
    let seqno = term.current_seqno();
    term.delete_lines(3);
    assert_all_contents(&term, file!(), line!(), &["1", "3", "", "a", "4", "5"]);
    term.assert_dirty_lines(seqno, &[2], None);
    assert_eq!(term.screen().visible_row_to_stable_row(0), 1);
    assert_eq!(term.screen().visible_row_to_stable_row(4), 5);

    // Return to normal, entire-screen scrolling, optimal number of lines marked dirty
    term.set_scroll_region(0, 4);
    term.cup(0, 4);
    let seqno = term.current_seqno();
    term.print("\nX");
    assert_all_contents(&term, file!(), line!(), &["1", "3", "", "a", "4", "5", "X"]);
    term.assert_dirty_lines(seqno, &[6], None);
    assert_eq!(term.screen().visible_row_to_stable_row(4), 6);
}

#[test]
fn test_alt_screen_region_scroll() {
    // Test that scrollback is never used, and lines below the scroll region
    //  aren't made dirty or invalid. Only the scroll region is marked dirty.
    let mut term = TestTerm::new(5, 1, 10);
    term.print("M\no\nn\nk\ne\ny");

    // Enter alternate-screen mode, saving current state
    term.set_mode("?1049", true);
    term.print("1\n2\n3\n4\n5");

    // Test scroll region that doesn't start on first row
    term.set_scroll_region(1, 2);
    term.cup(0, 2);
    let seqno = term.current_seqno();
    term.print("\na");
    assert_all_contents(&term, file!(), line!(), &["1", "3", "a", "4", "5"]);
    term.assert_dirty_lines(seqno, &[1, 2], None);
    assert_eq!(term.screen().visible_row_to_stable_row(4), 4);

    // Test scroll region that starts on first row, still no scrollback
    term.set_scroll_region(0, 1);
    term.cup(0, 1);
    let seqno = term.current_seqno();
    term.print("\nb");
    assert_all_contents(&term, file!(), line!(), &["3", "b", "a", "4", "5"]);
    term.assert_dirty_lines(seqno, &[0, 1], None);
    assert_eq!(term.screen().visible_row_to_stable_row(4), 4);

    // Return to normal, entire-screen scrolling
    //  Not optimal, the entire screen is marked dirty for every line scrolled
    term.set_scroll_region(0, 4);
    term.cup(0, 4);
    let seqno = term.current_seqno();
    term.print("\nX");
    assert_all_contents(&term, file!(), line!(), &["b", "a", "4", "5", "X"]);
    term.assert_dirty_lines(seqno, &[0, 1, 2, 3, 4], None);
    assert_eq!(term.screen().visible_row_to_stable_row(4), 4);

    // Leave alternate-mode and ensure screen is restored, with all lines marked dirty
    let seqno = term.current_seqno();
    term.set_mode("?1049", false);
    assert_all_contents(&term, file!(), line!(), &["M", "o", "n", "k", "e", "y"]);
    term.assert_dirty_lines(seqno, &[0, 1, 2, 3, 4], None);
    assert_eq!(term.screen().visible_row_to_stable_row(0), 1);
}

#[test]
fn test_region_scrollback_limit() {
    // Ensure scrollback is truncated properly, when it reaches the line limit
    let mut term = TestTerm::new(4, 1, 2);
    term.print("1\n2\n3\n4");
    term.set_scroll_region(0, 1);
    term.cup(0, 1);

    let seqno = term.current_seqno();
    term.print("A\nB\nC\nD");
    assert_all_contents(&term, file!(), line!(), &["A", "B", "C", "D", "3", "4"]);
    term.assert_dirty_lines(seqno, &[0, 1, 2, 3, 4, 5], None);
    assert_eq!(term.screen().visible_row_to_stable_row(4), 7);
}

#[test]
fn test_hyperlinks() {
    let mut term = TestTerm::new(3, 5, 0);
    let link = Arc::new(Hyperlink::new("http://example.com"));
    term.hyperlink(&link);
    term.print("hello");
    term.hyperlink_off();

    let mut linked = CellAttributes::default();
    linked.set_hyperlink(Some(Arc::clone(&link)));

    assert_lines_equal(
        file!(),
        line!(),
        &term.screen().visible_lines(),
        &[
            Line::from_text("hello", &linked, SEQ_ZERO, None),
            "".into(),
            "".into(),
        ],
        Compare::TEXT | Compare::ATTRS,
    );

    term.hyperlink(&link);
    term.print("he");
    // Resetting pen should not reset the link
    term.print("\x1b[m");
    term.print("y!!");

    assert_lines_equal(
        file!(),
        line!(),
        &term.screen().visible_lines(),
        &[
            Line::from_text_with_wrapped_last_col("hello", &linked, SEQ_ZERO),
            Line::from_text("hey!!", &linked, SEQ_ZERO, None),
            "".into(),
        ],
        Compare::TEXT | Compare::ATTRS,
    );

    let otherlink = Arc::new(Hyperlink::new_with_id("http://example.com/other", "w00t"));

    // Switching link and turning it off
    term.hyperlink(&otherlink);
    term.print("wo");
    // soft reset also disables hyperlink attribute
    term.soft_reset();
    term.print("00t");

    let mut partial_line = Line::from_text("wo00t", &CellAttributes::default(), SEQ_ZERO, None);
    partial_line.set_cell(
        0,
        Cell::new(
            'w',
            CellAttributes::default()
                .set_hyperlink(Some(Arc::clone(&otherlink)))
                .clone(),
        ),
        SEQ_ZERO,
    );
    partial_line.set_cell(
        1,
        Cell::new(
            'o',
            CellAttributes::default()
                .set_hyperlink(Some(Arc::clone(&otherlink)))
                .clone(),
        ),
        SEQ_ZERO,
    );

    assert_lines_equal(
        file!(),
        line!(),
        &term.screen().visible_lines(),
        &[
            Line::from_text_with_wrapped_last_col("hello", &linked, SEQ_ZERO),
            Line::from_text_with_wrapped_last_col("hey!!", &linked, SEQ_ZERO),
            partial_line,
        ],
        Compare::TEXT | Compare::ATTRS,
    );
}

/// Collects what the terminal writes back to the program.
#[derive(Clone, Default)]
struct Replies(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Replies {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_reply_is_written_before_the_output_that_asked_for_it_returns() {
    let replies = Replies::default();
    let mut term = Terminal::new(
        TerminalSize {
            rows: 4,
            cols: 20,
            pixel_width: 160,
            pixel_height: 64,
            dpi: 0,
        },
        Arc::new(TestTermConfig {
            scrollback: 0,
            unicode_version: UnicodeVersion::new(9),
        }),
        "WezTerm",
        "O_o",
        Box::new(replies.clone()),
    );
    term.advance_bytes("\x1b[2;3H\x1b[6n");
    assert_eq!(replies.0.lock().unwrap().as_slice(), b"\x1b[2;3R");
}

#[test]
fn enabling_focus_tracking_reports_the_current_focus() {
    for (focused, report) in [(true, b"\x1b[I"), (false, b"\x1b[O")] {
        let replies = Replies::default();
        let mut term = Terminal::new(
            TerminalSize::default(),
            Arc::new(TestTermConfig {
                scrollback: 0,
                unicode_version: UnicodeVersion::new(9),
            }),
            "WezTerm",
            "O_o",
            Box::new(replies.clone()),
        );
        term.focus_changed(focused);
        term.advance_bytes("\x1b[?1004h");
        assert_eq!(replies.0.lock().unwrap().as_slice(), report);
    }
}

#[test]
fn a_run_of_combining_marks_is_cut_to_the_cell_limit() {
    let mut term = TestTerm::new(2, 10, 0);
    term.print(format!("e{}", "\u{301}".repeat(1000)));
    let lines = term.screen().visible_lines();
    let cell = lines[0].get_cell(0).unwrap();
    assert_eq!(cell.str().chars().count(), 32);
    assert!(cell.str().starts_with("e\u{301}"));
}

#[test]
fn a_tab_over_blank_cells_leaves_a_tab_where_it_started() {
    let mut term = TestTerm::new(2, 20, 0);
    term.print("ab\tcd\r\nxy");
    term.print("\x1b[1;3H\tz");
    let lines = term.screen().visible_lines();
    assert_eq!(lines[0].get_cell(2).unwrap().str(), "\t");
    assert_eq!(lines[0].get_cell(8).unwrap().str(), "z");
    // A tab over written text moves the cursor and leaves the text alone.
    term.print("\x1b[2;1H\t");
    assert_eq!(term.screen().visible_lines()[1].as_str(), "xy");
}

#[test]
fn physical_lines_read_in_order_once_the_history_ring_wraps() {
    let mut term = TestTerm::new(4, 20, 10);
    for n in 0..100 {
        term.print(format!("row-{n}\r\n"));
    }
    let screen = term.screen();
    let all: Vec<String> = screen
        .all_lines()
        .iter()
        .map(|l| l.as_str().into_owned())
        .collect();
    let mut seen = vec![];
    screen.with_phys_lines(0..screen.scrollback_rows(), |lines| {
        seen = lines.iter().map(|l| l.as_str().into_owned()).collect();
    });
    assert_eq!(seen, all);
    assert_eq!(seen[0], "row-87");
}

#[test]
fn a_combining_mark_in_a_later_read_joins_the_character_before_it() {
    let mut term = TestTerm::new(2, 10, 0);
    term.print("e");
    term.print("\u{301}x");
    let lines = term.screen().visible_lines();
    assert_eq!(lines[0].get_cell(0).unwrap().str(), "e\u{301}");
    assert_eq!(lines[0].get_cell(1).unwrap().str(), "x");
    // At the right margin the cursor waits on the last cell, which the mark joins.
    term.print("\r\n123456789");
    term.print("0");
    term.print("\u{301}");
    assert_eq!(
        term.screen().visible_lines()[1].get_cell(9).unwrap().str(),
        "0\u{301}"
    );
}

#[test]
fn ascii_runs_mark_their_wrap_and_line_drawing_still_remaps() {
    let mut term = TestTerm::new(3, 10, 0);
    term.print("0123456789abc");
    assert_visible_contents(&term, file!(), line!(), &["0123456789", "abc", ""]);
    let lines = term.screen().visible_lines();
    assert!(lines[0].last_cell_was_wrapped());
    assert!(!lines[1].last_cell_was_wrapped());
    term.print("\x1b(0qq\x1b(Bq");
    assert_visible_contents(&term, file!(), line!(), &["0123456789", "abc──q", ""]);
}

#[test]
fn synchronized_output_follows_its_mode_and_a_full_reset_ends_it() {
    let mut term = TestTerm::new(3, 10, 0);
    assert!(!term.synchronized_output());
    term.set_mode("?2026", true);
    assert!(term.synchronized_output());
    term.set_mode("?2026", false);
    assert!(!term.synchronized_output());
    term.set_mode("?2026", true);
    term.print("\x1bc");
    assert!(!term.synchronized_output());
    term.set_mode("?2026", true);
    term.end_synchronized_output();
    assert!(!term.synchronized_output());
}

#[test]
fn mixed_text_keeps_the_graphemes_that_join_an_ascii_character() {
    let mut term = TestTerm::new(2, 20, 0);
    // A combining mark and a keycap join the ASCII character before them, an
    // Arabic number sign the one after it; the ASCII between stays one a cell.
    term.print("abe\u{301}cd 1\u{fe0f}\u{20e3}xy\u{600}9z \u{65e5}ok");
    let cells: Vec<String> = term.screen().visible_lines()[0]
        .visible_cells()
        .map(|c| c.str().to_string())
        .collect();
    assert_eq!(
        cells,
        [
            "a",
            "b",
            "e\u{301}",
            "c",
            "d",
            " ",
            "1\u{fe0f}\u{20e3}",
            "x",
            "y",
            "\u{600}9",
            "z",
            " ",
            "\u{65e5}",
            "o",
            "k"
        ]
    );
}

#[test]
fn the_uk_charset_prints_a_pound_sign_for_a_hash_in_any_text() {
    let mut term = TestTerm::new(2, 20, 0);
    // ESC ( A selects the United Kingdom set; ESC ( B the US one again.
    term.print("\x1b(Aa#b \u{65e5}#\x1b(B#");
    let line = &term.screen().visible_lines()[0];
    assert_eq!(line.as_str().trim_end(), "a£b \u{65e5}£#");
}

#[test]
fn text_printed_whole_wraps_as_it_does_printed_a_grapheme_at_a_time() {
    let text =
        "ascii 日本語 wörld e\u{301} Ελληνικά текст 😀 한국어 ab界cd 1\u{fe0f}\u{20e3}".repeat(4);
    let cells = |term: &TestTerm| -> Vec<(String, usize)> {
        term.screen()
            .visible_lines()
            .iter()
            .flat_map(|line| {
                line.visible_cells()
                    .map(|c| (c.str().to_string(), c.width()))
                    .collect::<Vec<_>>()
            })
            .collect()
    };
    for cols in [7, 11, 13, 80] {
        let mut whole = TestTerm::new(12, cols, 0);
        whole.print(&text);
        let mut pieces = TestTerm::new(12, cols, 0);
        for g in finl_unicode::grapheme_clusters::Graphemes::new(&text) {
            pieces.print(g);
        }
        assert_eq!(cells(&whole), cells(&pieces), "{} columns", cols);
        let (a, b) = (whole.cursor_pos(), pieces.cursor_pos());
        assert_eq!((a.x, a.y), (b.x, b.y), "{} columns", cols);
    }
}

#[test]
fn every_16_bit_character_prints_whole_as_it_does_a_grapheme_at_a_time() {
    let text: Vec<char> = (0x20..0x10000)
        .filter(|c| !(0x7f..0xa0).contains(c))
        .filter_map(char::from_u32)
        .collect();
    let cells = |term: &TestTerm| -> Vec<(String, usize)> {
        term.screen()
            .visible_lines()
            .iter()
            .flat_map(|line| {
                line.visible_cells()
                    .map(|c| (c.str().to_string(), c.width()))
                    .collect::<Vec<_>>()
            })
            .collect()
    };
    let widths = std::collections::HashMap::from([(0x41, 2), (0x3b1, 2), (0x4e00, 1)]);
    let versions = [
        UnicodeVersion::new(9),
        UnicodeVersion::new(8),
        UnicodeVersion {
            ambiguous_are_wide: true,
            ..UnicodeVersion::new(9)
        },
        UnicodeVersion {
            cell_widths: Some(Arc::new(widths)),
            ..UnicodeVersion::new(9)
        },
    ];
    for version in versions {
        for chunk in text.chunks(300) {
            let chunk: String = chunk.iter().collect();
            let mut whole = TestTerm::with_unicode(24, 37, 0, version.clone());
            whole.print(&chunk);
            let mut pieces = TestTerm::with_unicode(24, 37, 0, version.clone());
            for g in finl_unicode::grapheme_clusters::Graphemes::new(&chunk) {
                pieces.print(g);
            }
            let first = chunk.chars().next().map(|c| c as u32);
            let (a, b) = (cells(&whole), cells(&pieces));
            let near = |cells: &[(String, usize)], at: usize| {
                cells[at.saturating_sub(2)..(at + 3).min(cells.len())].to_vec()
            };
            if let Some(at) = (0..a.len().max(b.len())).find(|&i| a.get(i) != b.get(i)) {
                panic!(
                    "{version:?} from {first:x?}, cell {at}: {:?} printed whole, {:?} a grapheme at a time",
                    near(&a, at),
                    near(&b, at)
                );
            }
            let (a, b) = (whole.cursor_pos(), pieces.cursor_pos());
            assert_eq!((a.x, a.y), (b.x, b.y), "{version:?} from {first:x?}");
        }
    }
}

fn assert_history_rows(term: &TestTerm, rows: usize) {
    let lines = term.screen().all_lines();
    for (n, line) in lines.iter().take(rows).enumerate() {
        assert_eq!(
            line.as_str().trim_end(),
            format!("row-{n} link 界"),
            "row {n}"
        );
        let first = line.visible_cells().next().unwrap();
        assert_eq!(
            first.attrs().foreground(),
            wezterm_cell::color::ColorAttribute::PaletteIndex((n % 8) as u8),
            "row {n}"
        );
        let link = line.visible_cells().nth(format!("row-{n} ").len()).unwrap();
        assert_eq!(
            link.attrs().hyperlink().unwrap().uri(),
            format!("https://e/{n}")
        );
        let wide = line.visible_cells().find(|c| c.str() == "界").unwrap();
        assert_eq!(wide.width(), 2);
    }
}

// The history's running byte count agrees with one taken row by row.
fn assert_counted_history_bytes(term: &TestTerm) {
    let screen = term.screen();
    let history = screen.scrollback_rows() - screen.physical_rows;
    let mut counted = 0;
    screen.with_phys_lines(0..history, |lines| {
        counted += lines.iter().map(|line| line.heap_bytes()).sum::<usize>();
    });
    assert_eq!(screen.history_bytes(), counted);
}

#[test]
fn compacted_history_reads_back_whole_and_survives_a_rewrap() {
    let mut term = TestTerm::new(10, 40, 5000);
    let mut out = String::new();
    for n in 0..3000 {
        out.push_str(&format!(
            "\x1b[3{}mrow-{n} \x1b]8;;https://e/{n}\x1b\\link\x1b]8;;\x1b\\ 界\x1b[0m\r\n",
            n % 8
        ));
    }
    term.print(out);
    term.compact_history();
    assert_counted_history_bytes(&term);
    assert_history_rows(&term, 2990);
    // The read inflated the rows; compacting again stores them compressed.
    term.compact_history();
    assert_counted_history_bytes(&term);
    assert_history_rows(&term, 2990);
    // A narrower screen rewraps every row, cold ones included, and a wider
    // one joins them back.
    term.resize(TerminalSize {
        rows: 10,
        cols: 12,
        pixel_width: 96,
        pixel_height: 160,
        dpi: 0,
    });
    term.resize(TerminalSize {
        rows: 10,
        cols: 40,
        pixel_width: 320,
        pixel_height: 160,
        dpi: 0,
    });
    term.compact_history();
    assert_history_rows(&term, 2990);
}

#[test]
fn history_a_read_inflated_compresses_again_by_its_blocks_after_an_eviction() {
    let mut term = TestTerm::new(10, 40, 3000);
    let mut out = String::new();
    for n in 0..3000 {
        out.push_str(&format!(
            "\x1b[3{}mrow-{n} \x1b]8;;https://e/{n}\x1b\\link\x1b]8;;\x1b\\ 界\x1b[0m\r\n",
            n % 8
        ));
    }
    term.print(out);
    term.compact_history();
    // Rows that leave the history from its oldest end leave its first block
    // short.
    let mut more = String::new();
    for n in 3000..3010 {
        more.push_str(&format!("row-{n}\r\n"));
    }
    term.print(more);
    let screen = term.screen();
    let history = screen.scrollback_rows() - screen.physical_rows;
    screen.with_phys_lines(0..history, |lines| {
        for line in lines {
            let _ = line.as_str();
        }
    });
    term.recompress_read_history();
    assert_counted_history_bytes(&term);
    let screen = term.screen();
    let mut rows = Vec::new();
    screen.with_phys_lines(0..history, |lines| {
        rows.extend(lines.iter().map(|l| (*l).clone()))
    });
    assert!(rows.iter().all(|line| !line.cold_and_inflated()));
    // Each block's rows are one run, of at most a block's rows.
    let mut run = 1;
    for pair in rows.windows(2) {
        if pair[0].shares_cold_block(&pair[1]) {
            run += 1;
            assert!(run <= 64, "{}", run);
        } else {
            run = 1;
        }
    }
    assert_eq!(rows[0].as_str().trim_end(), "row-1 link 界");
}

#[derive(Debug)]
struct ByteBoundConfig {
    bytes: usize,
}
impl TerminalConfiguration for ByteBoundConfig {
    fn scrollback_size(&self) -> usize {
        100_000
    }

    fn scrollback_bytes(&self) -> usize {
        self.bytes
    }

    fn color_palette(&self) -> ColorPalette {
        ColorPalette::default()
    }
}

#[test]
fn history_keeps_its_newest_rows_within_its_byte_bound() {
    let mut term = Terminal::new(
        TerminalSize {
            rows: 10,
            cols: 40,
            pixel_width: 320,
            pixel_height: 160,
            dpi: 0,
        },
        Arc::new(ByteBoundConfig { bytes: 256 * 1024 }),
        "WezTerm",
        "O_o",
        Box::new(Vec::new()),
    );
    let mut out = String::new();
    for n in 0..20_000 {
        out.push_str(&format!(
            "\x1b[3{}mrow-{n} of the history\x1b[0m\r\n",
            n % 8
        ));
    }
    term.advance_bytes(out);
    let screen = term.screen();
    let kept = screen.scrollback_rows() - 10;
    assert!(kept < 20_000, "{}", kept);
    assert!(
        screen.history_bytes() <= 256 * 1024,
        "{}",
        screen.history_bytes()
    );
    // The rows kept are the newest, oldest first, up to the screen's.
    let lines = screen.all_lines();
    let first = 19_991 - kept;
    for (i, line) in lines.iter().take(kept).enumerate() {
        assert_eq!(
            line.as_str().trim_end(),
            format!("row-{} of the history", first + i)
        );
    }
    // Compacted rows hold markedly less.
    let before = term.screen().history_bytes();
    term.compact_history();
    let compacted = term.screen().history_bytes();
    assert!(compacted < before * 3 / 4, "{} of {}", compacted, before);
}

#[derive(Debug)]
struct KittyKeyboardConfig;
impl TerminalConfiguration for KittyKeyboardConfig {
    fn color_palette(&self) -> ColorPalette {
        ColorPalette::default()
    }

    fn enable_kitty_keyboard(&self) -> bool {
        true
    }
}

#[test]
fn a_program_pushes_and_pops_kitty_keyboard_flags() {
    use wezterm_escape_parser::csi::KittyKeyboardFlags;
    let mut term = Terminal::new(
        TerminalSize {
            rows: 4,
            cols: 20,
            pixel_width: 160,
            pixel_height: 64,
            dpi: 0,
        },
        Arc::new(KittyKeyboardConfig),
        "WezTerm",
        "O_o",
        Box::new(Vec::new()),
    );
    assert_eq!(term.kitty_keyboard_flags(), None);
    term.advance_bytes("\x1b[>1u");
    assert_eq!(
        term.kitty_keyboard_flags(),
        Some(KittyKeyboardFlags::DISAMBIGUATE_ESCAPE_CODES)
    );
    let shift_enter = input_types::KeyEvent {
        key: input_types::KeyCode::Char('\r'),
        modifiers: input_types::Modifiers::SHIFT,
        leds: input_types::KeyboardLedStatus::empty(),
        repeat_count: 1,
        key_is_down: true,
        raw: None,
        #[cfg(windows)]
        win32_uni_char: None,
    };
    assert_eq!(
        shift_enter.encode_kitty(term.kitty_keyboard_flags().unwrap()),
        "\x1b[13;2u"
    );
    term.advance_bytes("\x1b[<u");
    assert_eq!(term.kitty_keyboard_flags(), None);
}

#[test]
fn text_runs_leave_split_characters_and_c1_controls_to_the_parser() {
    let mut term = TestTerm::new(3, 20, 0);
    // An é split across two writes prints once, whole.
    term.print(b"x\xc3");
    term.print(b"\xa9y");
    // U+009B written as UTF-8 is CSI: this sets red, then prints "z".
    term.print("\u{9b}31mz".as_bytes());
    // A byte that can't begin a character is left out, as the parser has it.
    term.print(b"\xff!");
    let line = &term.screen().visible_lines()[0];
    assert_eq!(line.as_str().trim_end(), "xéyz!");
    let z = line.visible_cells().find(|c| c.str() == "z").unwrap();
    assert_eq!(
        z.attrs().foreground(),
        wezterm_cell::color::ColorAttribute::PaletteIndex(1)
    );
}

#[test]
fn rows_that_scroll_in_take_only_the_pens_background() {
    let mut term = TestTerm::new(3, 10, 10);
    term.print("\x1b[4;31;42mx\r\n\r\n\r\n");
    let lines = term.screen().visible_lines();
    let blank = lines[2].visible_cells().next().unwrap();
    assert_eq!(
        blank.attrs().background(),
        wezterm_cell::color::ColorAttribute::PaletteIndex(2)
    );
    assert_eq!(
        blank.attrs().foreground(),
        wezterm_cell::color::ColorAttribute::Default
    );
    assert_eq!(blank.attrs().underline(), wezterm_cell::Underline::None);
}
