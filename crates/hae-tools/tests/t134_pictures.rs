//! T134 (test-RT134): fix-T121's sizes of a picture (T121-002), by shapes its own test does not
//! use. Each picture is too large on a side once drawn; the size the sniff gives must be at least
//! the drawn one, so the limit of 8000 px a side refuses each (or no size refuses it as unreadable).
//! Bytes only: nothing is decoded or drawn here, and nothing leaves the process.

use hae_tools::builtin::{NotRead, is_picture, sniff_image};

fn size(b: &[u8]) -> Option<(u32, u32)> {
    sniff_image(b).and_then(|(_, size)| size)
}

/// Refused, by its size or as a header that cannot be read: never taken as a picture.
fn refused(b: &[u8], what: &str) {
    match is_picture(b) {
        Err(NotRead::TooWide(..) | NotRead::BadHeader | NotRead::Binary) => {}
        other => panic!("{what}: {other:?} (sniffed {:?})", sniff_image(b)),
    }
}

/// A frame of `w`x`h` at `x`,`y`, its colour table `lct` (the flags' low bits), two-colour LZW data.
fn frame(x: u16, y: u16, w: u16, h: u16, lct: Option<u8>) -> Vec<u8> {
    let mut out = vec![0x2c];
    for v in [x, y, w, h] {
        out.extend(v.to_le_bytes());
    }
    match lct {
        Some(bits) => {
            out.push(0x80 | bits);
            out.extend(vec![0u8; 3 << (bits + 1)]);
        }
        None => out.push(0),
    }
    out.extend(b"\x02\x02\x44\x01\0");
    out
}

const SCREEN_1X1: &[u8] = b"GIF89a\x01\0\x01\0\0\0\0";

/// Extensions a walk must step over with their sub-blocks: a comment of many blocks, a plain-text
/// block (its own grid size in its data), an application block; then the large frame.
#[test]
fn a_gif_frame_after_comments_text_and_application_blocks_is_counted() {
    let mut gif = SCREEN_1X1.to_vec();
    gif.extend(b"\x21\xfe");
    for _ in 0..40 {
        gif.push(255);
        gif.extend([b'c'; 255]);
    }
    gif.push(0);
    gif.extend(b"\x21\x01\x0c\0\0\0\0\x01\0\x01\0\x08\x08\x01\x00\x02hi\0");
    gif.extend(b"\x21\xff\x0bNETSCAPE2.0\x03\x01\0\0\0");
    gif.extend(frame(0, 0, 9000, 1, None));
    gif.push(0x3b);
    assert_eq!(size(&gif), Some((9000, 1)));
    refused(&gif, "after the extensions");
}

/// A first frame with a local colour table of 256 entries, then the large frame: the table is
/// stepped over by its size, not read as blocks.
#[test]
fn a_gif_frame_after_a_local_colour_table_is_counted() {
    let mut gif = SCREEN_1X1.to_vec();
    gif.extend(frame(0, 0, 1, 1, Some(7)));
    gif.extend(frame(0, 0, 1, 9000, None));
    gif.push(0x3b);
    assert_eq!(size(&gif), Some((1, 9000)));
    refused(&gif, "after a local table");
    // A global table of 256 entries before the first block.
    let mut gif = b"GIF89a\x01\0\x01\0\x87\0\0".to_vec();
    gif.extend(vec![0u8; 768]);
    gif.extend(frame(8999, 0, 2, 1, None));
    gif.push(0x3b);
    assert_eq!(size(&gif), Some((9001, 1)));
    refused(&gif, "after a global table");
}

/// A stray zero between blocks (decoders stop there or step over it): the sniff steps over it and
/// counts what follows, so it is never smaller than what is drawn.
#[test]
fn a_gif_with_a_stray_zero_before_its_large_frame_is_refused() {
    let mut gif = SCREEN_1X1.to_vec();
    gif.extend(frame(0, 0, 1, 1, None));
    gif.extend([0, 0, 0]);
    gif.extend(frame(0, 0, 9000, 9000, None));
    gif.push(0x3b);
    assert_eq!(size(&gif), Some((9000, 9000)));
    refused(&gif, "a stray zero");
}

/// A descriptor cut after its width: the width still counts.
#[test]
fn a_gif_cut_inside_its_descriptor_is_judged_by_what_is_there() {
    let mut gif = SCREEN_1X1.to_vec();
    gif.extend(b"\x2c\0\0\0\0\x28\x23");
    assert_eq!(size(&gif).map(|(w, _)| w), Some(9000));
    refused(&gif, "a cut descriptor");
}

fn sof(marker: u8, side: u16) -> Vec<u8> {
    let [h, l] = side.to_be_bytes();
    vec![0xff, marker, 0, 11, 8, h, l, h, l, 1, 1, 0x11, 0]
}

/// The usual camera file: an Exif segment that holds a small thumbnail, frame header and all, then
/// the large picture's frame header. The segment is stepped over by its length.
#[test]
fn a_jpeg_thumbnail_inside_its_exif_segment_does_not_size_it() {
    let mut thumb = vec![0xff, 0xd8];
    thumb.extend(sof(0xc0, 8));
    thumb.extend([0xff, 0xd9]);
    let mut app1 = b"Exif\0\0".to_vec();
    app1.extend(&thumb);
    let mut jpeg = vec![0xff, 0xd8, 0xff, 0xe1];
    jpeg.extend(u16::try_from(app1.len() + 2).unwrap().to_be_bytes());
    jpeg.extend(app1);
    jpeg.extend(sof(0xc0, 9000));
    assert_eq!(size(&jpeg), Some((9000, 9000)));
    refused(&jpeg, "a thumbnail first");
}

/// Fill bytes before a marker, and the frame headers of the other kinds (progressive, lossless,
/// arithmetic): each sizes the picture.
#[test]
fn a_jpeg_frame_after_fill_bytes_or_of_another_kind_sizes_it() {
    for marker in [0xc0, 0xc1, 0xc2, 0xc3, 0xc9, 0xca, 0xcb, 0xcf] {
        let mut jpeg = vec![0xff, 0xd8, 0xff, 0xff, 0xff];
        jpeg.extend(sof(marker, 9000));
        assert_eq!(size(&jpeg), Some((9000, 9000)), "{marker:x}");
        refused(&jpeg, &format!("{marker:x}"));
    }
    // A table segment whose bytes look like a frame header: stepped over by its length.
    let mut jpeg = vec![0xff, 0xd8, 0xff, 0xc4, 0, 15];
    jpeg.extend(&sof(0xc0, 1)[..13]);
    jpeg.extend(sof(0xc0, 9000));
    assert_eq!(size(&jpeg), Some((9000, 9000)));
}
