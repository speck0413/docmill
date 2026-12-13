fn main() {
    println!("cargo:rerun-if-env-changed=DOCMILL_MODELS");
    if std::env::var_os("CARGO_FEATURE_FULL").is_some() {
        let file = std::path::PathBuf::from(
            std::env::var_os("DOCMILL_MODELS")
                .expect("full requires DOCMILL_MODELS pointing to the offline model directory"),
        )
        .join("heron/model.safetensors");
        assert!(
            file.is_file(),
            "full requires {} under DOCMILL_MODELS",
            file.display()
        );
        #[cfg(feature = "full")]
        {
            use sha2::{Digest, Sha256};
            let bytes = std::fs::read(&file).expect("read Heron model");
            assert_eq!(
                Sha256::digest(bytes)
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect::<String>(),
                "00333a43451945aaf89db8ca9c0a17e75d1537c17db60fdb91aa95f4c7929e0c",
                "unexpected Heron checkpoint under DOCMILL_MODELS"
            );
        }
        println!("cargo:rerun-if-changed={}", file.display());
        println!(
            "cargo:rustc-env=HERON_WEIGHTS={}",
            file.canonicalize().unwrap().display()
        );
    }
}
