//! `cargo test --test download -- --ignored` needs the internet, so it doesn't run by default.
mod common;
use common::*;
use serde_json::json;

#[test]
fn rejects_anything_but_a_link() {
    let b = Bench::new();
    for text in ["hello", "--exec calc https://example.com", "file:///C:/Windows/win.ini", "https://a.b c"] {
        assert!(b.text("download-video", text, json!({})).unwrap_err().message.contains("one complete link"), "{text}");
    }
}

#[test]
#[ignore = "needs the internet"]
fn downloads_from_youtube() {
    let b = Bench::new();
    // "Big Buck Bunny" trailer by the Blender Foundation, CC BY 3.0.
    let link = "https://www.youtube.com/watch?v=YE7VzlLtp-4";
    let video = b.text("download-video", link, json!({"quality": "480"})).unwrap().files;
    assert!(streams(&video[0])[0].starts_with("h264"), "{:?}", streams(&video[0]));
    let sound = b.text("download-video", link, json!({"quality": "mp3"})).unwrap().files;
    assert!(streams(&sound[0])[0].starts_with("mp3"));
}

#[test]
#[ignore = "needs the internet"]
fn clear_errors_for_bad_links() {
    let b = Bench::new();
    let message = |link| b.text("download-video", link, json!({})).unwrap_err().message;
    assert!(message("https://no-such-site.invalid/video").contains("could not be reached"));
    assert!(message("https://example.com/").contains("No video was found"));
}

#[test]
#[ignore = "needs the internet"]
fn updates_the_downloader() {
    let b = Bench::new();
    let engines = b.folders().engines;
    let version = engines.update_downloader().unwrap();
    assert!(version >= engines.downloader_version());
}
