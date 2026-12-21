//! `pdf.fixture.test`: a two-page text PDF, a two-column PDF, a scanned PDF (an image, no text layer), a
//! malformed PDF, and HTML served as a PDF. Built at request time by a small writer with a correct xref.

use crate::content::{Rng, seed};
use crate::reply::{Reply, Req, page};

pub fn handle(r: &Req) -> Reply {
    let pdf = |b: Vec<u8>| Reply::new(200, "application/pdf", b);
    match r.path.as_str() {
        "/robots.txt" => Reply::text(super::sites::ALLOW_ALL),
        "/" => Reply::html(page(
            "PDFs",
            "",
            "<ul><li><a href=\"/text.pdf\">text</a></li><li><a href=\"/two-column.pdf\">two columns</a></li><li><a href=\"/scanned.pdf\">scanned</a></li><li><a href=\"/malformed.pdf\">malformed</a></li><li><a href=\"/not-a.pdf\">not a pdf</a></li></ul>",
        )),
        "/text.pdf" => pdf(text_pdf()),
        "/two-column.pdf" => pdf(two_column_pdf()),
        "/scanned.pdf" => pdf(scanned_pdf()),
        "/malformed.pdf" => pdf(malformed_pdf()),
        "/not-a.pdf" => Reply::new(
            200,
            "application/pdf",
            page("Not a PDF", "", "<p>HTML bytes.</p>"),
        ),
        _ => Reply::not_found(),
    }
}

/// Lines of text, wrapped at about 80 characters.
fn lines(seed_str: &str, n: usize) -> Vec<String> {
    let mut rng = Rng::new(seed(seed_str));
    let text = rng.paragraph(n);
    let mut out = vec![String::new()];
    for w in text.split(' ') {
        if out.last().unwrap().len() + w.len() > 80 {
            out.push(String::new());
        }
        let last = out.last_mut().unwrap();
        if !last.is_empty() {
            last.push(' ');
        }
        last.push_str(w);
    }
    out
}

fn text_block(x: u32, y: u32, lines: &[String]) -> String {
    let body: String = lines
        .iter()
        .map(|l| {
            format!(
                "({}) Tj T*\n",
                l.replace('\\', "\\\\")
                    .replace('(', "\\(")
                    .replace(')', "\\)")
            )
        })
        .collect();
    format!("BT /F1 11 Tf 14 TL {x} {y} Td\n{body}ET\n")
}

/// Serialises `objects` (object `i + 1` is `objects[i]`; a `Vec<u8>` body is a stream) with an xref table.
fn write(objects: &[(String, Option<Vec<u8>>)]) -> Vec<u8> {
    let mut out = b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n".to_vec();
    let mut offsets = Vec::new();
    for (i, (dict, stream)) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend(format!("{} 0 obj\n", i + 1).bytes());
        match stream {
            Some(data) => {
                out.extend(format!("<< {dict} /Length {} >>\nstream\n", data.len()).bytes());
                out.extend(data);
                out.extend(b"\nendstream\n");
            }
            None => out.extend(format!("{dict}\n").bytes()),
        }
        out.extend(b"endobj\n");
    }
    let xref = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).bytes());
    for o in offsets {
        out.extend(format!("{o:010} 00000 n \n").bytes());
    }
    out.extend(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        )
        .bytes(),
    );
    out
}

/// Catalog, pages, font, then one page + content stream per entry of `contents`.
fn document(contents: Vec<String>) -> Vec<u8> {
    let n = contents.len();
    let kids: String = (0..n).map(|i| format!("{} 0 R ", 4 + 2 * i)).collect();
    let mut objs = vec![
        ("<< /Type /Catalog /Pages 2 0 R >>".to_string(), None),
        (
            format!("<< /Type /Pages /Kids [{kids}] /Count {n} >>"),
            None,
        ),
        (
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
            None,
        ),
    ];
    for (i, c) in contents.into_iter().enumerate() {
        objs.push((format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 3 0 R >> >> /Contents {} 0 R >>", 5 + 2 * i), None));
        objs.push((String::new(), Some(c.into_bytes())));
    }
    write(&objs)
}

pub fn text_pdf() -> Vec<u8> {
    let p1 = format!(
        "{}{}",
        text_block(72, 740, &["Fixture paper, page one".to_string()]),
        text_block(72, 700, &lines("pdf-p1", 6))
    );
    let p2 = format!(
        "{}{}",
        text_block(72, 740, &["Page two: results".to_string()]),
        text_block(72, 700, &lines("pdf-p2", 6))
    );
    document(vec![p1, p2])
}

pub fn two_column_pdf() -> Vec<u8> {
    let left: Vec<String> = lines("col-left", 8)
        .iter()
        .map(|l| l.chars().take(38).collect())
        .collect();
    let right: Vec<String> = lines("col-right", 8)
        .iter()
        .map(|l| l.chars().take(38).collect())
        .collect();
    document(vec![format!(
        "{}{}",
        text_block(50, 740, &left),
        text_block(320, 740, &right)
    )])
}

pub fn scanned_pdf() -> Vec<u8> {
    // a 2×2 grey image drawn over the page; object 6 (after catalog, pages, font, page, content)
    let image = ("/Type /XObject /Subtype /Image /Width 2 /Height 2 /ColorSpace /DeviceGray /BitsPerComponent 8".to_string(), Some(vec![0x40, 0x80, 0xc0, 0xff]));
    let objs = vec![
        ("<< /Type /Catalog /Pages 2 0 R >>".to_string(), None),
        ("<< /Type /Pages /Kids [4 0 R] /Count 1 >>".to_string(), None),
        ("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(), None),
        ("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /XObject << /Im1 6 0 R >> >> /Contents 5 0 R >>".to_string(), None),
        (String::new(), Some(b"q 612 0 0 792 0 0 cm /Im1 Do Q\n".to_vec())),
        image,
    ];
    write(&objs)
}

pub fn malformed_pdf() -> Vec<u8> {
    let mut b = text_pdf();
    // break the xref offsets and cut the file in the middle of a stream
    let cut = b.len() * 2 / 3;
    b.truncate(cut);
    b.extend(b"\nxref\n0 9999\nnot an xref\ntrailer\n<< /Size 9999 /Root 77 0 R /Prev -5 >>\nstartxref\n999999999\n%%EOF\n");
    b
}
