mod common;

use common::Fixture;
use hae_protocol::keys;
use hae_tools::ToolError;
use hae_tools::builtin::ReadTool;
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
