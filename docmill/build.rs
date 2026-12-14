fn main() {
    println!("cargo:rerun-if-env-changed=DOCMILL_MODELS");
    #[cfg(feature = "full")]
    {
        use sha2::{Digest, Sha256};
        let root = std::path::PathBuf::from(
            std::env::var_os("DOCMILL_MODELS")
                .expect("full requires DOCMILL_MODELS pointing to the offline model directory"),
        );
        println!("cargo:rerun-if-env-changed=DOCMILL_TABLEFORMER");
        let variant = std::env::var("DOCMILL_TABLEFORMER").unwrap_or_else(|_| "fast".into());
        let digest = match variant.as_str() {
            "fast" => "3119563aab5a7c96fda4d621119b63fd8806272b86c30936d15507616422f718",
            "accurate" => "2a7d6c924b3cd12fb99a09280ca9c33a89c5d60b93253617d2e088c1a40374d9",
            _ => panic!("DOCMILL_TABLEFORMER must be fast or accurate"),
        };
        println!("cargo:rustc-env=TF_VARIANT={variant}");
        for (key, path, expected) in [
            (
                "HERON",
                "heron/model.safetensors".into(),
                "00333a43451945aaf89db8ca9c0a17e75d1537c17db60fdb91aa95f4c7929e0c",
            ),
            (
                "TF",
                format!("tableformer/{variant}/tableformer_{variant}.safetensors"),
                digest,
            ),
            (
                "OCR_DETECTION",
                "ppocr/PP-OCRv6_det_small.onnx".into(),
                "090f04abcd9d9a7498bc4ebf677e4cb9bdce1fe4197ddb7e529f1ef44e1ff94f",
            ),
            (
                "OCR_RECOGNITION",
                "ppocr/PP-OCRv6_rec_small.onnx".into(),
                "6f327246b50388f3c176ae304bd95767ea6dc0c9ae92153ef8cbe210b3c14884",
            ),
        ] {
            let file = root.join(path);
            assert!(
                file.is_file(),
                "full requires {} under DOCMILL_MODELS",
                file.display()
            );
            assert_eq!(
                Sha256::digest(std::fs::read(&file).unwrap())
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect::<String>(),
                expected,
                "unexpected {key} checkpoint"
            );
            println!("cargo:rerun-if-changed={}", file.display());
            println!(
                "cargo:rustc-env={key}_WEIGHTS={}",
                file.canonicalize().unwrap().display()
            );
        }
    }
}
