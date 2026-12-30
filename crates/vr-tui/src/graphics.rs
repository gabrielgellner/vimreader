//! Pictures, drawn with kitty's graphics protocol, which kitty and Ghostty both have. A picture is
//! sent to the terminal ahead of time under an id, and placeholder characters in the text say
//! where it goes. As they're text, a picture scrolls with the post, is cut at the window's edge,
//! and can have a window drawn over it. The protocol's side is after vimtracker's.

use std::io::{self, Cursor, Write};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use ratatui::style::Color;

/// The character that stands for a piece of a picture.
const PLACEHOLDER: char = '\u{10EEEE}';
/// The most characters a picture can cover across or down: one for each mark that numbers a row
/// or a column.
pub const MOST_CELLS: usize = 297;
/// The marks that give a placeholder's row and column, all of kitty's `rowcolumn-diacritics.txt`,
/// which Ghostty has in the same order.
#[rustfmt::skip]
const POSITIONS: [char; MOST_CELLS] = [
    '\u{305}', '\u{30D}', '\u{30E}', '\u{310}', '\u{312}', '\u{33D}', '\u{33E}', '\u{33F}', '\u{346}',
    '\u{34A}', '\u{34B}', '\u{34C}', '\u{350}', '\u{351}', '\u{352}', '\u{357}', '\u{35B}', '\u{363}',
    '\u{364}', '\u{365}', '\u{366}', '\u{367}', '\u{368}', '\u{369}', '\u{36A}', '\u{36B}', '\u{36C}',
    '\u{36D}', '\u{36E}', '\u{36F}', '\u{483}', '\u{484}', '\u{485}', '\u{486}', '\u{487}', '\u{592}',
    '\u{593}', '\u{594}', '\u{595}', '\u{597}', '\u{598}', '\u{599}', '\u{59C}', '\u{59D}', '\u{59E}',
    '\u{59F}', '\u{5A0}', '\u{5A1}', '\u{5A8}', '\u{5A9}', '\u{5AB}', '\u{5AC}', '\u{5AF}', '\u{5C4}',
    '\u{610}', '\u{611}', '\u{612}', '\u{613}', '\u{614}', '\u{615}', '\u{616}', '\u{617}', '\u{657}',
    '\u{658}', '\u{659}', '\u{65A}', '\u{65B}', '\u{65D}', '\u{65E}', '\u{6D6}', '\u{6D7}', '\u{6D8}',
    '\u{6D9}', '\u{6DA}', '\u{6DB}', '\u{6DC}', '\u{6DF}', '\u{6E0}', '\u{6E1}', '\u{6E2}', '\u{6E4}',
    '\u{6E7}', '\u{6E8}', '\u{6EB}', '\u{6EC}', '\u{730}', '\u{732}', '\u{733}', '\u{735}', '\u{736}',
    '\u{73A}', '\u{73D}', '\u{73F}', '\u{740}', '\u{741}', '\u{743}', '\u{745}', '\u{747}', '\u{749}',
    '\u{74A}', '\u{7EB}', '\u{7EC}', '\u{7ED}', '\u{7EE}', '\u{7EF}', '\u{7F0}', '\u{7F1}', '\u{7F3}',
    '\u{816}', '\u{817}', '\u{818}', '\u{819}', '\u{81B}', '\u{81C}', '\u{81D}', '\u{81E}', '\u{81F}',
    '\u{820}', '\u{821}', '\u{822}', '\u{823}', '\u{825}', '\u{826}', '\u{827}', '\u{829}', '\u{82A}',
    '\u{82B}', '\u{82C}', '\u{82D}', '\u{951}', '\u{953}', '\u{954}', '\u{F82}', '\u{F83}', '\u{F86}',
    '\u{F87}', '\u{135D}', '\u{135E}', '\u{135F}', '\u{17DD}', '\u{193A}', '\u{1A17}', '\u{1A75}', '\u{1A76}',
    '\u{1A77}', '\u{1A78}', '\u{1A79}', '\u{1A7A}', '\u{1A7B}', '\u{1A7C}', '\u{1B6B}', '\u{1B6D}', '\u{1B6E}',
    '\u{1B6F}', '\u{1B70}', '\u{1B71}', '\u{1B72}', '\u{1B73}', '\u{1CD0}', '\u{1CD1}', '\u{1CD2}', '\u{1CDA}',
    '\u{1CDB}', '\u{1CE0}', '\u{1DC0}', '\u{1DC1}', '\u{1DC3}', '\u{1DC4}', '\u{1DC5}', '\u{1DC6}', '\u{1DC7}',
    '\u{1DC8}', '\u{1DC9}', '\u{1DCB}', '\u{1DCC}', '\u{1DD1}', '\u{1DD2}', '\u{1DD3}', '\u{1DD4}', '\u{1DD5}',
    '\u{1DD6}', '\u{1DD7}', '\u{1DD8}', '\u{1DD9}', '\u{1DDA}', '\u{1DDB}', '\u{1DDC}', '\u{1DDD}', '\u{1DDE}',
    '\u{1DDF}', '\u{1DE0}', '\u{1DE1}', '\u{1DE2}', '\u{1DE3}', '\u{1DE4}', '\u{1DE5}', '\u{1DE6}', '\u{1DFE}',
    '\u{20D0}', '\u{20D1}', '\u{20D4}', '\u{20D5}', '\u{20D6}', '\u{20D7}', '\u{20DB}', '\u{20DC}', '\u{20E1}',
    '\u{20E7}', '\u{20E9}', '\u{20F0}', '\u{2CEF}', '\u{2CF0}', '\u{2CF1}', '\u{2DE0}', '\u{2DE1}', '\u{2DE2}',
    '\u{2DE3}', '\u{2DE4}', '\u{2DE5}', '\u{2DE6}', '\u{2DE7}', '\u{2DE8}', '\u{2DE9}', '\u{2DEA}', '\u{2DEB}',
    '\u{2DEC}', '\u{2DED}', '\u{2DEE}', '\u{2DEF}', '\u{2DF0}', '\u{2DF1}', '\u{2DF2}', '\u{2DF3}', '\u{2DF4}',
    '\u{2DF5}', '\u{2DF6}', '\u{2DF7}', '\u{2DF8}', '\u{2DF9}', '\u{2DFA}', '\u{2DFB}', '\u{2DFC}', '\u{2DFD}',
    '\u{2DFE}', '\u{2DFF}', '\u{A66F}', '\u{A67C}', '\u{A67D}', '\u{A6F0}', '\u{A6F1}', '\u{A8E0}', '\u{A8E1}',
    '\u{A8E2}', '\u{A8E3}', '\u{A8E4}', '\u{A8E5}', '\u{A8E6}', '\u{A8E7}', '\u{A8E8}', '\u{A8E9}', '\u{A8EA}',
    '\u{A8EB}', '\u{A8EC}', '\u{A8ED}', '\u{A8EE}', '\u{A8EF}', '\u{A8F0}', '\u{A8F1}', '\u{AAB0}', '\u{AAB2}',
    '\u{AAB3}', '\u{AAB7}', '\u{AAB8}', '\u{AABE}', '\u{AABF}', '\u{AAC1}', '\u{FE20}', '\u{FE21}', '\u{FE22}',
    '\u{FE23}', '\u{FE24}', '\u{FE25}', '\u{FE26}', '\u{10A0F}', '\u{10A38}', '\u{1D185}', '\u{1D186}', '\u{1D187}',
    '\u{1D188}', '\u{1D189}', '\u{1D1AA}', '\u{1D1AB}', '\u{1D1AC}', '\u{1D1AD}', '\u{1D242}', '\u{1D243}', '\u{1D244}',
];

/// The most base64 the protocol takes in one command.
const CHUNK: usize = 4096;
/// A character's size in pixels until the terminal says.
pub const DEFAULT_CELL: (u32, u32) = (15, 39);

/// A picture ready to send: a PNG no larger than it will be shown, and its size in pixels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub png: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

/// A drawing is made at most this many times its own size, to fill the column.
const MOST_DRAWING_SCALE: f32 = 4.0;
/// A photograph or chart is shown at up to twice its size in pixels, as a browser shows it on a
/// screen with small pixels. Anything narrower than this is an icon, and stays its own size.
const ICON_WIDTH: u32 = 64;

/// Reads a PNG, JPEG, GIF, WebP or SVG, and makes it no larger than `most` pixels across and
/// down. What shows through it is white, as on the page it was made for.
pub fn decode(bytes: &[u8], most: (u32, u32)) -> Result<Picture, String> {
    let most = (most.0.max(1), most.1.max(1));
    let start = String::from_utf8_lossy(&bytes[..bytes.len().min(1024)]).to_lowercase();
    if start.contains("<svg") || start.trim_start().starts_with("<?xml") {
        return drawing(bytes, most);
    }
    let mut picture = image::load_from_memory(bytes).map_err(|e| e.to_string())?;
    if picture.width() > most.0 || picture.height() > most.1 {
        picture = picture.thumbnail(most.0, most.1);
    }
    let mut pixels = picture.into_rgba8();
    for pixel in pixels.pixels_mut() {
        let alpha = u32::from(pixel[3]);
        if alpha < 255 {
            for channel in &mut pixel.0[..3] {
                *channel = ((u32::from(*channel) * alpha + 255 * (255 - alpha)) / 255) as u8;
            }
            pixel[3] = 255;
        }
    }
    let (width, height) = pixels.dimensions();
    let mut png = Vec::new();
    image::DynamicImage::ImageRgb8(image::DynamicImage::ImageRgba8(pixels).into_rgb8())
        .write_to(Cursor::new(&mut png), image::ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    Ok(Picture { png, width, height })
}

/// Draws an SVG as large as fits in `most`, on white.
fn drawing(bytes: &[u8], most: (u32, u32)) -> Result<Picture, String> {
    use resvg::{tiny_skia, usvg};
    thread_local! {
        // The system's fonts, for a drawing's words. Finding them takes a moment, so once a thread.
        static FONTS: usvg::FontdbResolver = usvg::FontdbResolver::system();
    }
    let tree = FONTS.with(|fonts| {
        let resolvers = usvg::Resolvers {
            font: fonts,
            ..usvg::Resolvers::default()
        };
        usvg::Tree::from_data(bytes, &usvg::Options::default(), &resolvers)
    });
    let tree = tree.map_err(|e| e.to_string())?;
    let size = tree.size();
    let scale = (most.0 as f32 / size.width())
        .min(most.1 as f32 / size.height())
        .min(MOST_DRAWING_SCALE);
    let width = ((size.width() * scale).round() as u32).max(1);
    let height = ((size.height() * scale).round() as u32).max(1);
    let mut pixmap = tiny_skia::Pixmap::new(width, height).ok_or("a drawing of no size")?;
    pixmap.fill(tiny_skia::Color::WHITE);
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    let png = pixmap.encode_png().map_err(|e| e.to_string())?;
    Ok(Picture { png, width, height })
}

/// How many characters across and down a picture covers, keeping its shape: up to twice its own
/// size, and no larger than fits in `most`.
pub fn cells(picture: (u32, u32), cell: (u32, u32), most: (usize, usize)) -> (usize, usize) {
    let (width, height) = (f64::from(picture.0.max(1)), f64::from(picture.1.max(1)));
    let (cell_width, cell_height) = (f64::from(cell.0.max(1)), f64::from(cell.1.max(1)));
    let most = (
        most.0.clamp(1, MOST_CELLS) as f64,
        most.1.clamp(1, MOST_CELLS) as f64,
    );
    let enlarged = if picture.0 >= ICON_WIDTH { 2.0 } else { 1.0 };
    let scale = (most.0 * cell_width / width)
        .min(most.1 * cell_height / height)
        .min(enlarged);
    let columns = (width * scale / cell_width).round().clamp(1.0, most.0);
    let rows = (height * scale / cell_height).round().clamp(1.0, most.1);
    (columns as usize, rows as usize)
}

/// A line of placeholders: one row of a picture this many characters across.
pub fn placeholder_row(row: usize, columns: usize) -> String {
    (0..columns.min(MOST_CELLS))
        .flat_map(|column| {
            [
                PLACEHOLDER,
                POSITIONS[row.min(MOST_CELLS - 1)],
                POSITIONS[column],
            ]
        })
        .collect()
}

/// The colour that tells the terminal which picture a placeholder belongs to.
pub fn id_color(id: u32) -> Color {
    Color::Rgb((id >> 16) as u8, (id >> 8) as u8, id as u8)
}

fn command(out: &mut impl Write, controls: &str, data: &[u8]) -> io::Result<()> {
    out.write_all(b"\x1b_G")?;
    out.write_all(controls.as_bytes())?;
    out.write_all(b";")?;
    out.write_all(data)?;
    out.write_all(b"\x1b\\")
}

/// Sends a picture, in pieces, to be shown over placeholders this many characters across and
/// down. `q=2` keeps the terminal from answering, as its answers would arrive as key presses.
pub fn transmit(
    out: &mut impl Write,
    id: u32,
    png: &[u8],
    (columns, rows): (usize, usize),
) -> io::Result<()> {
    let encoded = STANDARD.encode(png);
    let mut chunks = encoded.as_bytes().chunks(CHUNK).peekable();
    let mut first = true;
    while let Some(chunk) = chunks.next() {
        let more = u8::from(chunks.peek().is_some());
        let controls = if first {
            format!("a=T,U=1,f=100,i={id},c={columns},r={rows},q=2,m={more}")
        } else {
            format!("q=2,m={more}")
        };
        command(out, &controls, chunk)?;
        first = false;
    }
    Ok(())
}

/// Has the terminal forget a picture.
pub fn forget(out: &mut impl Write, id: u32) -> io::Result<()> {
    command(out, &format!("a=d,d=I,i={id},q=2"), &[])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        image::DynamicImage::new_rgb8(width, height)
            .write_to(Cursor::new(&mut bytes), image::ImageFormat::Png)
            .unwrap();
        bytes
    }

    #[test]
    fn a_picture_is_made_no_larger_than_it_will_be_shown() {
        let small = decode(&png(40, 20), (100, 100)).unwrap();
        assert_eq!((small.width, small.height), (40, 20));
        let large = decode(&png(400, 200), (100, 100)).unwrap();
        assert_eq!((large.width, large.height), (100, 50));
        assert!(decode(b"not a picture", (100, 100)).is_err());
    }

    #[test]
    fn a_drawing_fills_the_room_and_what_shows_through_is_white() {
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="10">
            <rect x="0" y="0" width="5" height="10" fill="black"/></svg>"#;
        let drawn = decode(svg, (60, 60)).unwrap();
        assert_eq!((drawn.width, drawn.height), (60, 30));
        let pixels = image::load_from_memory(&drawn.png).unwrap().into_rgb8();
        assert_eq!(pixels.get_pixel(2, 15).0, [0, 0, 0]);
        assert_eq!(pixels.get_pixel(50, 15).0, [255, 255, 255]);

        let mut clear = Vec::new();
        image::DynamicImage::new_rgba8(4, 4)
            .write_to(Cursor::new(&mut clear), image::ImageFormat::Png)
            .unwrap();
        let shown = image::load_from_memory(&decode(&clear, (60, 60)).unwrap().png).unwrap();
        assert_eq!(shown.into_rgb8().get_pixel(1, 1).0, [255, 255, 255]);
    }

    #[test]
    fn cells_keep_the_shape() {
        // Twice its own size where that fits, and an icon at its own.
        assert_eq!(cells((100, 80), (10, 20), (76, 30)), (20, 8));
        assert_eq!(cells((40, 40), (10, 20), (76, 30)), (4, 2));
        // Too wide: as wide as there's room for.
        assert_eq!(cells((2000, 1000), (10, 20), (76, 30)), (76, 19));
        // Too tall: as tall as there's room for, and narrower with it.
        assert_eq!(cells((400, 4000), (10, 20), (76, 30)), (6, 30));
        assert_eq!(cells((3, 3), (10, 20), (76, 30)), (1, 1));
    }

    #[test]
    fn a_picture_is_sent_in_pieces() {
        let mut out = Vec::new();
        transmit(&mut out, 7, &vec![0; 4000], (10, 4)).unwrap();
        let text = String::from_utf8(out).unwrap();
        let commands: Vec<&str> = text.split("\x1b\\").filter(|c| !c.is_empty()).collect();
        assert_eq!(commands.len(), 2);
        assert!(commands[0].starts_with("\x1b_Ga=T,U=1,f=100,i=7,c=10,r=4,q=2,m=1;"));
        assert!(commands[1].starts_with("\x1b_Gq=2,m=0;"));
        assert_eq!(
            placeholder_row(1, 2),
            "\u{10EEEE}\u{30D}\u{305}\u{10EEEE}\u{30D}\u{30D}"
        );
        assert_eq!(id_color(0x01_02_03), Color::Rgb(1, 2, 3));
    }
}
