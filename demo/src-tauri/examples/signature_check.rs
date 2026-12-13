//! Small fixed fixture for a signing rehearsal. Use the updater for real installs.
use minisign_verify::{PublicKey, Signature};
use std::path::Path;

fn matches_version(sig: &Signature, expected: &str) -> bool {
    let mut fields = sig
        .trusted_comment()
        .split('\t')
        .filter_map(|s| s.strip_prefix("version:"));
    fields.next() == Some(expected) && fields.next().is_none()
}

fn main() {
    let root = std::env::args_os().nth(1).expect("fixture directory");
    let path = Path::new(&root);
    let read = |name: &str| std::fs::read_to_string(path.join(name)).expect("fixture");
    let key = PublicKey::decode(&read("current.txt")).expect("public key");
    let other = PublicKey::decode(&read("other.txt")).expect("other key");
    let signature = Signature::decode(&read("signature.txt")).expect("signature");
    let bytes = std::fs::read(path.join("fixture.bin")).expect("data");
    key.verify(&bytes, &signature, false)
        .expect("valid signature");
    assert!(matches_version(&signature, "1.2.3"));
    assert!(!matches_version(&signature, "1.2.4"));
    assert!(other.verify(&bytes, &signature, false).is_err());
    let mut changed = bytes;
    changed[0] ^= 1;
    assert!(key.verify(&changed, &signature, false).is_err());
    println!("Valid signature and signed version. Wrong key, version and changed data rejected.");
}
