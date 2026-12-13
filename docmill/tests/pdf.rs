use docmill::{Block, parse};
use lopdf::{Document, Object, Stream, dictionary};
fn pdf(contents: &[&str]) -> Vec<u8> {
    let mut d = Document::with_version("1.5");
    let pages = d.new_object_id();
    let cmap=d.add_object(Stream::new(dictionary!{},b"/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n/CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n1 begincodespacerange\n<0000> <ffff>\nendcodespacerange\n1 beginbfchar\n<0001> <03A9>\nendbfchar\n1 beginbfrange\n<0002> <0003> <0041>\nendbfrange\nendcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n".to_vec()));
    let cid=d.add_object(dictionary!{"Type"=>"Font","Subtype"=>"Type0","BaseFont"=>"Custom","Encoding"=>"Identity-H","ToUnicode"=>cmap,"DescendantFonts"=>vec![dictionary!{"W"=>vec![1.into(),3.into(),500.into()]}.into()]});
    let font=d.add_object(dictionary!{"Type"=>"Font","Subtype"=>"Type1","BaseFont"=>"Helvetica-Bold","Encoding"=>"WinAnsiEncoding"});
    let image=d.add_object(Stream::new(dictionary!{"Type"=>"XObject","Subtype"=>"Image","Width"=>1,"Height"=>1,"ColorSpace"=>"DeviceRGB","BitsPerComponent"=>8},vec![255,0,0]));
    let form=d.add_object(Stream::new(dictionary!{"Subtype"=>"Form","Matrix"=>vec![1.into(),0.into(),0.into(),1.into(),5.into(),10.into()]},b"BT /F 10 Tf 10 10 Td (Nested) Tj ET".to_vec()));
    let mut kids = vec![];
    for s in contents {
        let stream = d.add_object(Stream::new(dictionary! {}, s.as_bytes().to_vec()));
        kids.push(Object::Reference(d.add_object(
            dictionary! {"Type"=>"Page","Parent"=>pages,"Contents"=>stream},
        )));
    }
    d.objects.insert(pages,dictionary!{"Type"=>"Pages","Count"=>kids.len() as i64,"Kids"=>kids,"MediaBox"=>vec![0.into(),0.into(),400.into(),500.into()],"Resources"=>dictionary!{"Font"=>dictionary!{"F"=>font,"C"=>cid},"XObject"=>dictionary!{"Im"=>image,"Form"=>form}}}.into());
    let root = d.add_object(dictionary! {"Type"=>"Catalog","Pages"=>pages});
    d.trailer.set("Root", root);
    let mut v = vec![];
    d.save_to(&mut v).unwrap();
    v
}
#[test]
fn text_state_and_images() {
    let d=parse("pdf",&pdf(&["q 2 0 0 2 20 10 cm BT /C 10 Tf 5 200 Td <000100020003> Tj ET Q BT /F 12 Tf 10 300 Td [(cost) -300 (\\200)] TJ ET /Form Do","q 100 0 0 100 0 0 cm /Im Do Q"])).unwrap();
    let c = &d.pages[0].cells[0];
    assert_eq!(c.text, "ΩAB");
    assert_eq!(c.size, 20.);
    assert_eq!(c.bbox[0], 30.);
    assert_eq!(c.bbox[2], 60.);
    assert!((c.bbox[3] - 90.).abs() < 5.);
    assert!(
        d.pages[0]
            .cells
            .iter()
            .any(|x| x.text == "Nested" && x.bbox[0] == 15.)
    );
    let m = d.to_markdown();
    assert!(
        m.contains("cost €") && m.contains("<!-- page: 2 -->"),
        "{m}"
    );
    assert!(d.pages[1].no_text && !d.warnings.is_empty());
    assert_eq!(d.assets.len(), 1);
}
#[test]
fn ruled_and_aligned() {
    let d=parse("pdf",&pdf(&["10 400 200 40 re 110 400 m 110 440 l 10 420 m 210 420 l S BT /F 10 Tf 20 425 Td (Name) Tj 100 0 Td (Age) Tj -100 -20 Td (Lee) Tj 100 0 Td (20) Tj ET",
 "BT /F 20 Tf 10 470 Td (Title) Tj /F 10 Tf 0 -40 Td (A) Tj 100 0 Td (B) Tj -100 -15 Td (x) Tj 100 0 Td (y) Tj -100 -15 Td (a) Tj 100 0 Td (b) Tj ET"])).unwrap();
    for p in &d.pages {
        assert!(
            p.blocks
                .iter()
                .any(|b| matches!(b,Block::Table(r) if r[0].len()==2)),
            "{:?}",
            p.blocks
        )
    }
    assert!(d.to_markdown().contains("## Title"))
}
