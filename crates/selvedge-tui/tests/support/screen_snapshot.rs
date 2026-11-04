#![allow(clippy::unwrap_used)]
use ratatui::buffer::Buffer;
use selvedge_tui::render::plain_text;
pub fn snapshot(buffer: &Buffer) -> String {
    let mut out = format!(
        "TEXT {}x{}\n{}STYLES (inclusive column ranges: foreground/background/modifiers)\n",
        buffer.area.width,
        buffer.area.height,
        plain_text(buffer)
    );
    for y in 0..buffer.area.height {
        let mut x = 0;
        while x < buffer.area.width {
            let cell = buffer.cell((x, y)).unwrap();
            let style = (cell.fg, cell.bg, cell.modifier);
            let start = x;
            while x + 1 < buffer.area.width {
                let next = buffer.cell((x + 1, y)).unwrap();
                if (next.fg, next.bg, next.modifier) != style {
                    break;
                }
                x += 1;
            }
            out.push_str(&format!(
                "{y:02}:{start:03}-{x:03} {:?}/{:?}/{:?}\n",
                style.0, style.1, style.2
            ));
            x += 1;
        }
    }
    out
}
