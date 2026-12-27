mod common;
use common::*;
use serde_json::json;

#[test]
fn json_keeps_numbers_order_and_strings() {
    let b = Bench::new();
    let source = r#"{"b":12345678901234567890.10,"a":[1,{}, [ ] ,"x: {,} \" \\"],"a":null}"#;
    let pretty = b.text("json-formatter", source, json!({})).unwrap().text.unwrap();
    assert_eq!(
        pretty,
        "{\n  \"b\": 12345678901234567890.10,\n  \"a\": [\n    1,\n    {},\n    [],\n    \"x: {,} \\\" \\\\\"\n  ],\n  \"a\": null\n}"
    );
    let compact = b.text("json-formatter", &pretty, json!({"style": "0"})).unwrap().text.unwrap();
    assert_eq!(compact, source.replace(", [ ] ,", ",[],"));
    assert!(b.text("json-formatter", "{\"a\": }", json!({})).unwrap_err().message.contains("line 1"));
}

#[test]
fn encoders_round_trip() {
    let b = Bench::new();
    let source = "Merhaba dünya? & = +/ 🎉";
    for (tool, values) in [("base64", json!({})), ("base64", json!({"url": true})), ("url-encode", json!({}))] {
        let encoded = b.text(tool, source, values).unwrap().text.unwrap();
        assert!(encoded.is_ascii() && !encoded.contains(' '));
        assert_eq!(b.text(tool, &encoded, json!({"mode": "decode"})).unwrap().text.unwrap(), source);
    }
    assert_eq!(b.text("base64", "aGk", json!({"mode": "decode"})).unwrap().text.unwrap(), "hi");
    assert!(b.text("base64", "//79", json!({"mode": "decode"})).unwrap_err().message.contains("binary"));
    assert!(b.text("base64", "%%%", json!({"mode": "decode"})).is_err());
}

#[test]
fn hashes_match_known_values() {
    let b = Bench::new();
    let path = b.path("bin");
    std::fs::write(&path, "abc").unwrap();
    let known = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    let outcome = b.run("hash-files", &[&path], json!({"expected": known.to_uppercase()}));
    let text = outcome.text.unwrap();
    assert!(text.contains(known) && text.contains("900150983cd24fb0d6963f7d28e17f72") && text.contains("a9993e364706816aba3e25717850c26c9cd0d89d"));
    assert!(outcome.note.unwrap().contains("SHA-256 checksum matches"));
    let spaced: String = known.as_bytes().chunks(2).map(|c| String::from_utf8_lossy(c).into_owned() + " ").collect();
    for expected in [format!("SHA256: {known}"), format!("{known} *setup.exe"), spaced] {
        assert!(b.run("hash-files", &[&path], json!({"expected": expected})).note.is_some(), "{expected}");
    }
    assert!(b.try_run("hash-files", &[&path], json!({"expected": "abc"})).unwrap_err().message.contains("does NOT match"));
}

#[test]
fn uuids_are_unique() {
    let b = Bench::new();
    for version in ["4", "7"] {
        let text = b.text("uuid", "", json!({"count": 1000, "version": version})).unwrap().text.unwrap();
        let unique: std::collections::HashSet<_> = text.lines().collect();
        assert_eq!(unique.len(), 1000);
        assert!(text.lines().all(|id| id.len() == 36 && &id[14..15] == version));
    }
}

#[test]
fn qr_code_has_the_right_shape() {
    let b = Bench::new();
    let outcome = b.text("qr-code", "https://example.com", json!({})).unwrap();
    assert!(outcome.preview.unwrap().contains("<svg"));
    let picture = image::open(&outcome.files[0]).unwrap().to_luma8();
    let modules = picture.width() / 16 - 8;
    assert_eq!(modules, 25);
    let dark = |x: u32, y: u32| picture.get_pixel((x + 4) * 16 + 8, (y + 4) * 16 + 8).0[0] == 0;
    // The three corner squares.
    assert!(dark(0, 0) && dark(24, 0) && dark(0, 24) && !dark(1, 1) && dark(3, 3));
    assert!(b.text("qr-code", &"x".repeat(5000), json!({})).unwrap_err().message.contains("too long"));
}
