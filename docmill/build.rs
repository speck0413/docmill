/// Compile the C shim over docling-parse and link the static libraries that
/// scripts/build-docling-parse.sh leaves in $DOCLING_PARSE_BUILD.
#[cfg(feature = "docling")]
fn docling_parse() {
    use std::path::PathBuf;
    println!("cargo:rerun-if-env-changed=DOCLING_PARSE_BUILD");
    println!("cargo:rerun-if-changed=native/docling_parse_shim.cpp");
    let root = PathBuf::from(std::env::var_os("DOCLING_PARSE_BUILD").expect(
        "the docling feature needs DOCLING_PARSE_BUILD: run scripts/build-docling-parse.sh and point it at the result",
    ));
    let src = root.join("src");
    let build = root.join("build");
    let ext = src.join("externals");
    let mut cc = cc::Build::new();
    cc.cpp(true)
        .std("c++20")
        .opt_level(3)
        .file("native/docling_parse_shim.cpp")
        .define("NDEBUG", None)
        .define("BL_STATIC", None)
        .define("BL_BUILD_RELEASE", None)
        .define("LOGURU_WITH_STREAMS", "1")
        .define("OPJ_STATIC", None)
        .define("ROOT_PATH", "\"/nonexistent\"")
        .warnings(false);
    for dir in ["src", "src/edit", "src/parse", "src/pybind", "src/render", "src/third_party"] {
        cc.include(src.join(dir));
    }
    cc.include(build.join("_deps/logurugitrepo-src"));
    cc.include(build.join("_deps/blend2d-src"));
    for dir in ["include/qpdf", "include", "include/openjpeg-2.5", "include/freetype2"] {
        cc.include(ext.join(dir));
    }
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        // As docling-parse's CMakeLists builds itself with MSVC.
        cc.flag("/utf-8").flag("/bigobj").define("_USE_MATH_DEFINES", None).define("NOMINMAX", None);
        // qpdf's headers include zlib.h: the zlib in $ZLIB_ROOT, which is also linked below.
        if let Some(zlib) = std::env::var_os("ZLIB_ROOT") {
            cc.include(PathBuf::from(zlib).join("include"));
        }
    }
    cc.compile("docling_parse_shim");
    println!("cargo:rustc-link-search=native={}", ext.join("lib").display());
    println!("cargo:rustc-link-search=native={}", build.join("_deps/logurugitrepo-build").display());
    println!("cargo:rustc-link-search=native={}", build.join("_deps/blend2d-build").display());
    println!("cargo:rustc-link-search=native={}", build.display());
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        // MSVC names libjpeg-turbo's static library jpeg-static, and zlib comes from $ZLIB_ROOT,
        // the same static zlib (built with /MD) docling-parse's CMake found.
        println!("cargo:rerun-if-env-changed=ZLIB_ROOT");
        let zlib = PathBuf::from(std::env::var_os("ZLIB_ROOT").expect(
            "the docling feature on Windows needs ZLIB_ROOT: the static zlib docling-parse was built with",
        ));
        println!("cargo:rustc-link-search=native={}", zlib.join("lib").display());
        for lib in ["qpdf", "jpeg-static", "openjp2", "lcms2", "loguru", "blend2d", "freetype", "pdfium_jbig2", "zlib"] {
            println!("cargo:rustc-link-lib=static={lib}");
        }
        for lib in ["advapi32", "dbghelp", "user32"] {
            println!("cargo:rustc-link-lib=dylib={lib}");
        }
        return;
    }
    for lib in ["qpdf", "jpeg", "openjp2", "lcms2", "loguru", "blend2d", "freetype", "pdfium_jbig2"] {
        println!("cargo:rustc-link-lib=static={lib}");
    }
    for lib in ["z", "dl", "m", "pthread", "rt", "resolv", "stdc++"] {
        println!("cargo:rustc-link-lib=dylib={lib}");
    }
}

fn main() {
    #[cfg(feature = "docling")]
    docling_parse();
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
