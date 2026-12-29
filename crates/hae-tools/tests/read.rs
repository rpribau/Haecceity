mod common;

use std::sync::atomic::Ordering;

use common::Fixture;
use hae_protocol::keys;
use hae_tools::ToolError;
use hae_tools::builtin::{NotRead, PersonFile, ReadTool, open_for_person};
use serde_json::json;

#[tokio::test]
async fn read_numbers_lines_and_asks() {
    let fx = Fixture::new();
    let path = fx.write("src/a.txt", "first\r\nsecond\n");
    let out = fx.run(&ReadTool, json!({"filePath": path})).await.unwrap();
    assert_eq!(
        out.output,
        format!(
            "<path>{}</path>\n<type>file</type>\n<content>\n1: first\n2: second\n</content>\n(End of file - total 2 lines)",
            path.display()
        )
    );
    assert_eq!(out.title, "src/a.txt");
    let asks = fx.gate.asks();
    assert_eq!(asks.len(), 1);
    assert_eq!(asks[0].permission, keys::READ);
    assert_eq!(asks[0].patterns, ["src/a.txt"]);
}

#[tokio::test]
async fn read_offset_limit_trailer() {
    let fx = Fixture::new();
    let text: String = (1..=10).map(|i| format!("l{i}\n")).collect();
    fx.write("a.txt", text);
    let out = fx
        .run(
            &ReadTool,
            json!({"filePath": "a.txt", "offset": 3, "limit": 2}),
        )
        .await
        .unwrap();
    assert!(out.output.contains("<content>\n3: l3\n4: l4\n</content>\n(Showing lines 3-4 of 10. Use offset=5 to continue.)"), "{}", out.output);

    let err = fx
        .run(&ReadTool, json!({"filePath": "a.txt", "offset": 20}))
        .await
        .unwrap_err();
    assert_eq!(
        err,
        ToolError::Failed("Offset 20 is out of range for this file (10 lines)".into())
    );
}

#[tokio::test]
async fn read_cuts_long_lines() {
    let fx = Fixture::new();
    fx.write("long.txt", "x".repeat(2500));
    let out = fx
        .run(&ReadTool, json!({"filePath": "long.txt"}))
        .await
        .unwrap();
    let expected = format!(
        "1: {}... (line truncated to 2000 chars)\n",
        "x".repeat(2000)
    );
    assert!(out.output.contains(&expected));
}

#[tokio::test]
async fn read_caps_output_at_50kb() {
    let fx = Fixture::new();
    let text: String = (1..=1500).map(|i| format!("{i:0>60}\n")).collect();
    fx.write("big.txt", text);
    let out = fx
        .run(&ReadTool, json!({"filePath": "big.txt"}))
        .await
        .unwrap();
    assert!(
        out.output
            .contains("(Output capped at 50 KB. Showing lines 1-"),
        "{}",
        &out.output[out.output.len() - 200..]
    );
}

#[tokio::test]
async fn read_refuses_binary() {
    let fx = Fixture::new();
    let path = fx.write("blob.dat2", [0u8, 159, 146, 150, 0, 1]);
    let err = fx
        .run(&ReadTool, json!({"filePath": path}))
        .await
        .unwrap_err();
    assert_eq!(
        err,
        ToolError::Failed(format!("Cannot read binary file: {}", path.display()))
    );
    let zip = fx.write("x.zip", "PK text");
    assert!(fx.run(&ReadTool, json!({"filePath": zip})).await.is_err());
}

#[tokio::test]
async fn read_missing_file_suggests() {
    let fx = Fixture::new();
    fx.write("config.jsonc", "{}");
    let err = fx
        .run(&ReadTool, json!({"filePath": "config.json"}))
        .await
        .unwrap_err();
    let ToolError::Failed(msg) = err else {
        panic!("{err:?}")
    };
    assert!(msg.starts_with(&format!(
        "File not found: {}",
        fx.path("config.json").display()
    )));
    assert!(msg.contains("Did you mean one of these?"), "{msg}");
    assert!(msg.contains(&fx.path("config.jsonc").display().to_string()));
}

#[tokio::test]
async fn read_lists_directory() {
    let fx = Fixture::new();
    fx.write("dir/b.txt", "");
    fx.write("dir/a.txt", "");
    fx.write("dir/sub/c.txt", "");
    let out = fx.run(&ReadTool, json!({"filePath": "dir"})).await.unwrap();
    assert_eq!(
        out.output,
        format!(
            "<path>{}</path>\n<type>directory</type>\n<entries>\na.txt\nb.txt\nsub/\n</entries>\n(3 entries)",
            fx.path("dir").display()
        )
    );
}

#[tokio::test]
async fn read_outside_project_asks_external_directory() {
    let fx = Fixture::new();
    let outside = fx.tmp.path().join("outside.txt");
    std::fs::write(&outside, "hi").unwrap();
    fx.run(&ReadTool, json!({"filePath": outside}))
        .await
        .unwrap();
    let asks = fx.gate.asks();
    assert_eq!(asks[0].permission, keys::EXTERNAL_DIRECTORY);
    let real_tmp = fx.tmp.path().canonicalize().unwrap();
    assert_eq!(asks[0].patterns, [format!("{}/*", real_tmp.display())]);
    assert_eq!(asks[1].permission, keys::READ);

    fx.gate.reject.lock().unwrap().push(keys::READ.into());
    let err = fx
        .run(&ReadTool, json!({"filePath": outside}))
        .await
        .unwrap_err();
    assert_eq!(err, ToolError::Rejected { feedback: None });
}

/// T21-004: a numeric text file with a `.dat` name is text. Its CRLF, tab-separated comma decimals
/// are not binary (the extension list named `dat`, so the file was refused unread).
#[tokio::test]
async fn read_reads_a_numeric_dat_file_as_text() {
    let fx = Fixture::new();
    let path = fx.write(
        "graphene.dat",
        "47183,554644\t19261,547207\r\n47184,1\t2,5\r\n",
    );
    let out = fx.run(&ReadTool, json!({"filePath": path})).await.unwrap();
    assert!(out.output.contains("1: 47183,554644"), "{}", out.output);
    assert!(out.output.contains("2: 47184,1"), "{}", out.output);
}

/// A PNG header: enough to be recognised and measured.
fn png(width: u32, height: u32) -> Vec<u8> {
    let mut b = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    b.extend(width.to_be_bytes());
    b.extend(height.to_be_bytes());
    b
}

fn message(err: ToolError) -> String {
    err.to_string()
}

/// T76-001: nobody is asked about a read that cannot succeed, inside or outside the project.
#[tokio::test]
async fn an_unreadable_binary_raises_no_ask() {
    let fx = Fixture::new();
    let outside = fx.tmp.path().join("preview.png");
    std::fs::write(&outside, png(10, 10)).unwrap();
    let zip = fx.tmp.path().join("a.zip");
    std::fs::write(&zip, b"PK\x03\x04\0\0").unwrap();
    for path in [&outside, &zip, &fx.write("in.png", png(1, 1))] {
        let err = fx
            .run(&ReadTool, json!({"filePath": path}))
            .await
            .unwrap_err();
        assert!(message(err).starts_with("Cannot read binary file: "));
    }
    assert_eq!(fx.gate.asks(), []);
    let err = fx
        .run(&ReadTool, json!({"filePath": outside}))
        .await
        .unwrap_err();
    assert!(message(err).contains("cannot read images"));
}

#[tokio::test]
async fn an_image_is_attached_by_content_for_a_model_that_reads_images() {
    let fx = Fixture::new();
    fx.gate.images.store(true, Ordering::Relaxed);
    let webp = b"RIFF\0\0\0\0WEBPVP8X\x0a\0\0\0\0\0\0\0\x1f\0\0\x0f\0\0".to_vec();
    let jpeg = b"\xff\xd8\xff\xe0\0\x04ab\xff\xc0\0\x0b\x08\0\x10\0\x20\0".to_vec();
    let gif = b"GIF89a\x20\0\x10\0\0\0".to_vec();
    for (name, bytes, kind) in [
        ("a.png", png(32, 16), "image/png, 32x16"),
        ("noext", jpeg, "image/jpeg, 32x16"),
        ("c.bin", gif, "image/gif, 32x16"),
        ("d.webp", webp, "image/webp, 32x16"),
    ] {
        let path = fx.tmp.path().join(name);
        std::fs::write(&path, bytes).unwrap();
        let out = fx.run(&ReadTool, json!({"filePath": path})).await.unwrap();
        assert!(out.output.contains(kind), "{}", out.output);
        assert!(out.metadata["image"]["data"].as_str().is_some());
    }
    // The ask for a path outside the project still applies.
    assert!(
        fx.gate
            .permissions()
            .contains(&keys::EXTERNAL_DIRECTORY.to_owned())
    );
}

#[tokio::test]
async fn an_oversized_image_is_refused_with_the_limit() {
    let fx = Fixture::new();
    fx.gate.images.store(true, Ordering::Relaxed);
    let mut big = png(10, 10);
    big.resize(4_000_000, 0);
    for (bytes, limit) in [(big, "3750000 bytes"), (png(10, 9000), "8000 px")] {
        let path = fx.tmp.path().join("big.png");
        std::fs::write(&path, bytes).unwrap();
        let err = fx
            .run(&ReadTool, json!({"filePath": path}))
            .await
            .unwrap_err();
        assert!(message(err).contains(limit));
    }
    assert_eq!(fx.gate.asks(), []);
}

/// 0.3.2 AT3a (`[A1]`): a person's path is decided as `read` decides, read up to the cap from what
/// was opened, and what cannot be given is said before anyone is asked.
#[tokio::test]
async fn a_persons_path_is_opened_once_capped_and_asked_as_read_asks() {
    let fx = Fixture::new();
    fx.write("a.txt", "0123456789");
    fx.write("b.bin", [0, 1, 2, 255]);
    fx.write("dir/x", "");
    let open = |rel: &str| {
        let (ctx, path) = (fx.ctx.clone(), fx.path(rel));
        async move { open_for_person(&ctx, &path, 4).await }
    };
    let file = open("a.txt").await.unwrap().unwrap();
    assert_eq!((file.path.as_str(), file.size), ("a.txt", 10));
    assert!(matches!(&file.what, PersonFile::Text(t) if t == b"01234"));
    assert_eq!(fx.gate.permissions(), [keys::READ]);
    let folder = open("dir").await.unwrap().unwrap();
    assert!(matches!(&folder.what, PersonFile::Folder(e) if e.len() == 1 && !e[0].1));
    assert_eq!(fx.gate.asks().len(), 2);
    let binary = open("b.bin").await.unwrap().unwrap();
    assert!(matches!(binary.what, PersonFile::Refused(NotRead::Binary)));
    assert!(open("nothing").await.unwrap().is_none());
    assert_eq!(fx.gate.asks().len(), 2, "nobody is asked for nothing");

    // The model reads no pictures: the person's picture is given all the same.
    let picture = png(32, 16);
    let outside = fx.tmp.path().join("shot");
    std::fs::write(&outside, &picture).unwrap();
    let file = open_for_person(&fx.ctx, &outside, 64)
        .await
        .unwrap()
        .unwrap();
    assert!(matches!(&file.what, PersonFile::Picture(p) if *p == picture));
    assert_eq!(fx.gate.permissions()[2], keys::EXTERNAL_DIRECTORY);
    fx.gate.reject.lock().unwrap().push(keys::READ.into());
    assert!(matches!(
        open("a.txt").await,
        Err(ToolError::Rejected { .. })
    ));
}

/// T121-002: the size told is the one a decoder draws, not the one a header claims.
#[test]
fn a_picture_is_sized_as_it_is_drawn() {
    use hae_tools::builtin::sniff_image;
    let size = |b: &[u8]| sniff_image(b).and_then(|(_, size)| size);
    // A 1x1 screen, a graphic control block, a 1x1 frame, then a 2x1 frame at x 9000.
    let mut gif = b"GIF89a\x01\0\x01\0\0\0\0".to_vec();
    gif.extend(b"\x21\xf9\x04\0\0\0\0\0");
    gif.extend(b"\x2c\0\0\0\0\x01\0\x01\0\0\x02\x02\x44\x01\0");
    gif.extend(b"\x2c\x28\x23\0\0\x02\0\x01\0\0\x02\x02\x44\x01\0\x3b");
    assert_eq!(size(&gif), Some((9002, 1)));
    // Cut short after the second descriptor: still judged by it.
    assert_eq!(size(&gif[..gif.len() - 5]), Some((9002, 1)));
    // A block no decoders agree on: no size.
    assert_eq!(size(b"GIF89a\x01\0\x01\0\0\0\0\x07"), None);
    assert_eq!(size(b"GIF89a\x01\0\x01\0\0\0\0\x21\xf9\x01\0\0"), None);
    // PNG: only an IHDR in first place.
    assert_eq!(
        size(b"\x89PNG\r\n\x1a\n\0\0\0\x04CgBI\0\0\0\x01\0\0\0\x01"),
        None
    );
    // JPEG: `FF 00` is no segment, so its "length" cannot skip the real frame header.
    let sof = |side: u16| {
        let [h, l] = side.to_be_bytes();
        vec![0xff, 0xc0, 0, 11, 8, h, l, h, l, 1, 1, 0x11, 0]
    };
    let mut jpeg = vec![0xff, 0xd8, 0xff, 0x00, 0, 15];
    jpeg.extend(sof(9000));
    jpeg.extend(sof(1));
    assert_eq!(size(&jpeg), None);
}
