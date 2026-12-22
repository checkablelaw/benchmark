use checkable_benchmark::digest::{sha256, sha512};
use std::io::Write;
use std::process::{Command, Stdio};

fn system(tool: &str, bytes: &[u8]) -> String {
    let mut child = Command::new(tool)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(bytes).unwrap();
    let out = child.wait_with_output().unwrap();
    String::from_utf8(out.stdout)
        .unwrap()
        .split(' ')
        .next()
        .unwrap()
        .to_string()
}

#[test]
fn digests_agree_with_the_system_tools_around_every_padding_boundary() {
    let bytes: Vec<u8> = (0..1000u32).map(|n| (n * 7 % 251) as u8).collect();
    for length in [
        0, 1, 55, 56, 57, 63, 64, 65, 111, 112, 113, 119, 120, 127, 128, 129, 1000,
    ] {
        let part = &bytes[..length];
        assert_eq!(sha256(part), system("sha256sum", part), "{length}");
        assert_eq!(sha512(part), system("sha512sum", part), "{length}");
    }
}
