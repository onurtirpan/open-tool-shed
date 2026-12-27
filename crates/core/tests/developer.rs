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

fn text_of(b: &Bench, tool: &str, text: &str, values: serde_json::Value) -> String {
    b.text(tool, text, values).unwrap_or_else(|e| panic!("{tool} {text}: {}", e.message)).text.unwrap()
}

#[test]
fn passwords_have_what_was_asked_for() {
    let b = Bench::new();
    let make = |values| b.text("password-generator", "", values).unwrap();
    let outcome = make(json!({"length": 128, "count": 100}));
    assert!(outcome.note.unwrap().contains("Very strong"));
    let text = outcome.text.unwrap();
    assert!(text.lines().count() == 100 && text.lines().all(|p| p.len() == 128));
    // 86 characters, each expected 149 times. A biased generator would be far off for some of them.
    let mut counts = std::collections::HashMap::new();
    text.chars().filter(|c| *c != '\n').for_each(|c| *counts.entry(c).or_insert(0) += 1);
    assert_eq!(counts.len(), 86);
    assert!(counts.values().all(|n| (75..225).contains(n)), "{counts:?}");

    // One of each kind, even in the shortest ones.
    for password in make(json!({"length": 4, "count": 100})).text.unwrap().lines() {
        let kinds: [fn(char) -> bool; 4] =
            [|c| c.is_ascii_lowercase(), |c| c.is_ascii_uppercase(), |c| c.is_ascii_digit(), |c| c.is_ascii_punctuation()];
        assert!(kinds.iter().all(|kind| password.contains(*kind)), "{password}");
    }
    let clear = make(json!({"length": 128, "count": 100, "clear": true, "symbols": false})).text.unwrap();
    assert!(!clear.contains(['0', 'O', 'o', '1', 'l', 'I']) && clear.contains(['8', 'a', 'Z']));
    let digits = make(json!({"length": 10, "letters": false, "symbols": false}));
    assert!(digits.text.unwrap().chars().all(|c| c.is_ascii_digit() || c == '\n') && digits.note.unwrap().contains("Weak"));
    assert!(b.text("password-generator", "", json!({"letters": false, "digits": false, "symbols": false})).is_err());

    let phrases = make(json!({"kind": "words", "words": 6, "count": 100}));
    assert!(phrases.note.unwrap().contains("about 66 bits"));
    let phrases = phrases.text.unwrap();
    assert!(phrases.lines().all(|p| p.split('-').count() == 6 && p.split('-').all(|w| (3..=8).contains(&w.len()) && w.is_ascii())));
    assert_eq!(phrases.lines().collect::<std::collections::HashSet<_>>().len(), 100);
}

/// Runs the converter on a file with this content.
fn table(b: &Bench, extension: &str, content: &[u8], values: serde_json::Value) -> String {
    let path = b.path(extension);
    std::fs::write(&path, content).unwrap();
    std::fs::read_to_string(b.one("csv-json", &path, values)).unwrap()
}

fn compact(json: &str) -> String {
    serde_json::from_str::<serde_json::Value>(json).unwrap();
    json.lines().map(str::trim_start).collect::<Vec<_>>().join("").replace("\": ", "\":")
}

#[test]
fn csv_to_json_keeps_every_value() {
    let b = Bench::new();
    let csv = "\u{feff}zip;name;price;ok;long\r\n01234;\"Ş; \"\"X\"\"\r\ny\";1.50;true;12345678901234567890\r\n90210;🎉;;false;1\r\n";
    assert_eq!(
        compact(&table(&b, "csv", csv.as_bytes(), json!({}))),
        r#"[{"zip":"01234","name":"Ş; \"X\"\r\ny","price":1.50,"ok":true,"long":"12345678901234567890"},{"zip":"90210","name":"🎉","price":null,"ok":false,"long":"1"}]"#
    );
    let cases = [
        // Commas inside numbers and quotes don't count as separators.
        ("a;b\n1,5;2,5\n", r#"[{"a":"1,5","b":"2,5"}]"#),
        ("a\tb\n-1\t0.5", r#"[{"a":-1,"b":0.5}]"#),
        ("sep=|\na|b\n1|2", r#"[{"a":1,"b":2}]"#),
        ("a,a,\n1,2,3,4\n\n5", r#"[{"a":1,"a 2":2,"column 3":3,"column 4":4},{"a":5,"a 2":null,"column 3":null,"column 4":null}]"#),
        ("n\n1e5\n", r#"[{"n":"1e5"}]"#),
        ("n\n-0\n", r#"[{"n":"-0"}]"#),
        ("a,b\n5\" pipe,", r#"[{"a":"5\" pipe","b":""}]"#),
        ("a,b\r1,2\r", r#"[{"a":1,"b":2}]"#),
        ("a,b\n", "[]"),
    ];
    for (csv, json) in cases {
        assert_eq!(compact(&table(&b, "csv", csv.as_bytes(), json!({}))), json, "{csv}");
    }
    assert_eq!(compact(&table(&b, "csv", b"1,x\n2,y", json!({"header": false, "values": false}))), r#"[["1","x"],["2","y"]]"#);
    let path = b.path("csv");
    for (csv, message) in [("a,b\n1,\"2\n3", "line 2 is never closed"), (" \n", "empty"), ("sep=;\n", "empty"), ("a\0b", "isn't a text file")] {
        std::fs::write(&path, csv).unwrap();
        let error = b.try_run("csv-json", &[&path], json!({})).unwrap_err();
        assert!(error.message.contains(message), "{}", error.message);
    }
}

#[test]
fn csv_from_excel_in_any_encoding() {
    let b = Bench::new();
    let wide: Vec<u8> = "\u{feff}ad\tşehir\n1\tİzmir\n".encode_utf16().flat_map(u16::to_le_bytes).collect();
    assert_eq!(compact(&table(&b, "txt", &wide, json!({}))), r#"[{"ad":1,"şehir":"İzmir"}]"#);
    let path = b.path("csv");
    std::fs::write(&path, b"name;city\nJos\xe9;K\xf6ln\n").unwrap();
    let outcome = b.run("csv-json", &[&path], json!({}));
    assert!(outcome.warning.unwrap().contains("isn't saved as UTF-8"));
    // Every western and Turkish code page has these two letters in the same place.
    assert!(std::fs::read_to_string(&outcome.files[0]).unwrap().contains("Köln"));
}

#[test]
fn json_to_csv_and_back() {
    let b = Bench::new();
    let json = r#"[{"b":12345678901234567890.10,"a":"x,\"y\"\nz"},{"a":" ş","c":{"d":[1, 2]},"b":null},{"c":true}]"#;
    let csv = table(&b, "json", json.as_bytes(), json!({}));
    assert_eq!(csv, "\u{feff}b,a,c\r\n12345678901234567890.10,\"x,\"\"y\"\"\nz\",\r\n,\" ş\",\"{\"\"d\"\":[1, 2]}\"\r\n,,true\r\n");
    let plain = json!({"excel": false, "separator": ";"});
    assert_eq!(table(&b, "json", br#"{"a":"1,5","b":"x;y"}"#, plain.clone()), "a;b\r\n1,5;\"x;y\"\r\n");
    assert_eq!(table(&b, "json", br#"[["a","b"],[1,2]]"#, plain.clone()), "a;b\r\n1;2\r\n");
    assert_eq!(table(&b, "json", br#"["x",null,"y"]"#, plain), "value\r\nx\r\n\"\"\r\ny\r\n");

    let source = r#"[{"id":"007","text":"a\r\n\"b\"","n":-1.5}]"#;
    let csv = table(&b, "json", source.as_bytes(), json!({"separator": "tab"}));
    assert_eq!(compact(&table(&b, "csv", csv.as_bytes(), json!({}))), source);

    let path = b.path("json");
    for (json, message) in [("[]", "empty"), ("[1,", "isn't valid JSON"), (r#"[{"a":"\ud800"}]"#, "can't be read")] {
        std::fs::write(&path, json).unwrap();
        let error = b.try_run("csv-json", &[&path], json!({})).unwrap_err();
        assert!(error.message.contains(message), "{}", error.message);
    }
}

#[test]
fn compare_shows_changed_lines() {
    let b = Bench::new();
    let (old, new) = (b.dir.join("old.txt"), b.dir.join("new.txt"));
    let compare = |a: &str, c: &str, values| {
        std::fs::write(&old, a).unwrap();
        std::fs::write(&new, c).unwrap();
        b.run("compare-text", &[&old, &new], values)
    };
    let outcome = compare("1\n2\n3\n4\n5\n6\n7\n8\n9\nş\n", "0\n1\n2\n3\n4\n5\n6\n7\n8\n9\nŞ\n", json!({}));
    let expected = "--- old.txt\n+++ new.txt\n@@ -0,0 +1,1 @@\n+0\n 1\n 2\n 3\n@@ -8,3 +9,3 @@\n 8\n 9\n-ş\n+Ş\n";
    let expected = expected.replace("@@ -0,0 +1,1 @@", "@@ -1,3 +1,4 @@").replace(" 8\n 9\n", " 7\n 8\n 9\n").replace("-8,3 +9,3", "-7,4 +8,4");
    assert_eq!(outcome.text.as_ref().unwrap(), &expected);
    assert_eq!(std::fs::read_to_string(&outcome.files[0]).unwrap(), expected);
    assert!(outcome.note.unwrap().starts_with("2 added and 1 removed"));

    assert!(compare("", "a", json!({})).text.unwrap().ends_with("@@ -0,0 +1,1 @@\n+a\n"));
    for (a, c, values, note) in [
        ("a\nb", "a\nb", json!({}), "same text"),
        ("a\r\nb\r\n", "a\nb\n", json!({}), "Only the line endings"),
        ("if x {\n\ty", "if  x{\n  Y", json!({"spaces": true, "case": true}), "chose to ignore"),
    ] {
        let outcome = compare(a, c, values);
        assert!(outcome.files.is_empty() && outcome.note.unwrap().contains(note), "{note}");
    }
    let error = b.try_run("compare-text", &[&old, &new, &old], json!({})).unwrap_err();
    assert!(error.message.contains("exactly two"));
}

#[test]
fn timestamps_in_both_directions() {
    let b = Bench::new();
    let expected = "Unix seconds: 1767225600\nUnix milliseconds: 1767225600";
    for text in ["1767225600", "1767225600000", " 1767225600000000 ", "1767225600000000000", "2026-01-01T00:00Z", "2026/01/01 03:00:00 +03:00"] {
        let text = text_of(&b, "timestamp", text, json!({}));
        assert!(text.contains(expected) && text.starts_with("UTC: Thursday, 2026-01-01 00:00:00\n"), "{text}");
    }
    let cases = [
        ("0", "1970-01-01T00:00:00Z"),
        ("-1.5", "1969-12-31T23:59:58.500Z"),
        ("1709210096.123", "2024-02-29T12:34:56.123Z"),
        ("2024-02-29 12:34:56.123 UTC", "2024-02-29T12:34:56.123Z"),
        ("2026-06-30T22:15-0530", "2026-07-01T03:45:00Z"),
        ("9999999999", "2286-11-20T17:46:39Z"),
    ];
    for (text, iso) in cases {
        assert!(text_of(&b, "timestamp", text, json!({})).contains(&format!("ISO 8601: {iso}\n")), "{text}");
    }
    assert!(text_of(&b, "timestamp", "5000", json!({"unit": "ms"})).contains("Unix seconds: 5\n"));
    assert!(text_of(&b, "timestamp", "2026-07-01", json!({"zone": "utc"})).contains("UTC: Wednesday, 2026-07-01 00:00:00\n"));
    // Whatever the time zone of this PC is, its own time comes back.
    for date in ["2026-01-15 12:00:00", "2026-07-15 12:00:00", "2010-07-15 12:00:00"] {
        let text = text_of(&b, "timestamp", date, json!({}));
        assert!(text.lines().nth(1).unwrap().contains(date), "{text}");
    }
    for text in [
        "99999999999999999999999999",
        "-99999999999",
        "2026-02-30",
        "2026-01-01 25:00",
        "tomorrow",
        "inf",
        "1e9",
        "2026-01",
        "-",
        "2026-01-01 12",
        "2026-01-01 +",
    ] {
        assert!(b.text("timestamp", text, json!({})).is_err(), "{text}");
    }
}

#[test]
fn jwt_shows_contents_and_warns() {
    use base64::Engine;
    let b = Bench::new();
    let token = |header: &str, payload: &str| {
        let encode = |text: &str| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(text);
        format!("{}.{}.c2ln", encode(header), encode(payload))
    };
    let expired = token(r#"{"alg":"HS256"}"#, r#"{"name":"Şule 🎉","id":12345678901234567890,"iat":1516239022,"exp":1516242622}"#);
    for text in [expired.clone(), format!("Authorization: Bearer {expired}\n"), format!("\"{}\n{}\"", &expired[..30], &expired[30..])] {
        let outcome = b.text("jwt-decoder", &text, json!({})).unwrap();
        assert!(outcome.warning.unwrap().contains("signature was NOT checked"));
        let text = outcome.text.unwrap();
        assert!(
            text.starts_with("Header\n{\n  \"alg\": \"HS256\"\n}\n\nPayload\n{\n  \"name\": \"Şule 🎉\",\n  \"id\": 12345678901234567890,"),
            "{text}"
        );
        assert!(
            text.contains("Expired: 2018-01-18 02:30:22 UTC, ") && text.contains("Issued: 2018-01-18 01:30:22 UTC, ") && text.ends_with(" years ago")
        );
    }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let later = text_of(&b, "jwt-decoder", &token("{}", &format!(r#"{{"exp":{},"nbf":{}}}"#, now + 7300, now + 3700)), json!({}));
    assert!(later.contains("\nExpires: ") && later.contains("in 2 hours") && later.contains("NOT valid before: ") && later.contains("in 1 hour"));
    assert!(text_of(&b, "jwt-decoder", &token("{}", "{}"), json!({})).contains("no end date"));
    for exp in ["1767225600000", "\"soon\"", "1e300", "-1e11"] {
        let text = text_of(&b, "jwt-decoder", &token("{}", &format!(r#"{{"exp":{exp}}}"#)), json!({}));
        assert!(text.contains("isn't a valid time"), "{text}");
    }
    let unsigned = b.text("jwt-decoder", &token(r#"{"alg":"None"}"#, "{}").replace("c2ln", ""), json!({})).unwrap();
    assert!(unsigned.warning.unwrap().contains("NO signature"));
    for (text, message) in [("a.b", "three parts"), ("a.b.c.d.e", "encrypted"), ("%.%.%", "damaged"), ("aGk.aGk.x", "damaged")] {
        assert!(b.text("jwt-decoder", text, json!({})).unwrap_err().message.contains(message), "{text}");
    }
}

#[test]
fn text_tools_know_letters_and_lines() {
    let b = Bench::new();
    let run = |mode: &str, language: &str, text: &str| text_of(&b, "text-tools", text, json!({"mode": mode, "language": language}));
    assert_eq!(run("upper", "tr", "iğne ılık İz"), "İĞNE ILIK İZ");
    assert_eq!(run("lower", "tr", "IĞDIR İZMİR I\u{307}"), "ığdır izmir i");
    assert_eq!(run("title", "tr", "istanbul IRMAK\r\nilk"), "İstanbul Irmak\r\nİlk");
    assert_eq!(run("upper", "any", "istanbul straße"), "ISTANBUL STRASSE");
    assert_eq!(run("lower", "any", "ΟΔΟΣ TITLE"), "οδος title");
    assert_eq!(
        run("title", "any", "don't STOP jean-luc 'quoted' re\u{301}sume\u{301}, 3rd 🎉x"),
        "Don't Stop Jean-Luc 'Quoted' Re\u{301}sume\u{301}, 3rd 🎉X"
    );

    assert_eq!(run("sort", "tr", "zil\nçam\nfile 10\ndal\nfile 2\ncam\nısı\nist"), "cam\nçam\ndal\nfile 2\nfile 10\nısı\nist\nzil");
    assert_eq!(text_of(&b, "text-tools", "a\r\nc\r\nb", json!({"mode": "sort", "reverse": true})), "c\r\nb\r\na");
    assert_eq!(run("sort", "any", "b\n\na"), "\na\nb");
    let outcome = b.text("text-tools", "b\r\na\r\nb\r\nB", json!({"mode": "unique"})).unwrap();
    assert_eq!((outcome.text.as_deref(), outcome.note.as_deref()), (Some("b\r\na\r\nB"), Some("1 of 4 lines were duplicates.")));
    assert_eq!(run("trim", "any", "  \n  a \t b\u{a0} \n\n c\n\n"), "a b\n\nc");
    let counted = run("count", "any", "Şu 2 kelime - tamam!\r\n\r\n  \r\nson 🎉\r\n");
    assert_eq!(counted, "Words: 5\nCharacters: 27\nCharacters without spaces: 20\nLines: 4\nParagraphs: 2");
}

#[test]
fn turkish_letters_sort_in_their_own_order() {
    let b = Bench::new();
    let sorted = text_of(&b, "text-tools", "Isparta\ninek\nırak\nIğdır\nibre\nhava\nİzmir\nısı\njale", json!({"mode": "sort", "language": "tr"}));
    assert_eq!(sorted, "hava\nIğdır\nırak\nısı\nIsparta\nibre\ninek\nİzmir\njale");
}

#[test]
fn finds_the_separator_between_other_commas() {
    let b = Bench::new();
    let path = b.path("csv");
    for (source, header, expected) in [
        ("1,5;2,5", false, r#"[["1,5","2,5"]]"#),
        ("Name, Vorname;Preis, EUR\nMay, Karl;3,50", true, r#"[{"Name, Vorname":"May, Karl","Preis, EUR":"3,50"}]"#),
        ("Sales of 2026\na;b\n1;2\n3;4", false, r#"[["Sales of 2026",""],["a","b"],["1","2"],["3","4"]]"#),
        ("a,b;c\n1,2\n3,4", false, r#"[["a","b;c"],["1","2"],["3","4"]]"#),
    ] {
        std::fs::write(&path, source).unwrap();
        let outcome = b.run("csv-json", &[&path], json!({"header": header, "values": false}));
        let made: serde_json::Value = serde_json::from_slice(&std::fs::read(&outcome.files[0]).unwrap()).unwrap();
        assert_eq!(made.to_string(), expected, "{source}");
        assert!(outcome.note.unwrap().contains("split at"));
    }
}

#[test]
fn accepts_headers_in_any_case_and_refuses_impossible_offsets() {
    let b = Bench::new();
    let token = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiJhIn0.c2ln";
    assert!(text_of(&b, "jwt-decoder", &format!("authorization: bearer {token}"), json!({})).contains("\"sub\""));
    assert!(b.text("timestamp", "2026-01-01 10:00+99:99", json!({})).is_err());
    assert!(b.text("timestamp", "2026-01-01 10:00+05:45", json!({})).is_ok());
}
