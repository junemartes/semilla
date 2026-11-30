use std::collections::BTreeSet;

use super::MacroRecord;

/// An index with two expansions (a call of `outer` in the source whose code calls `inner`),
/// one definition, and two regions: the region of `inner` inside no region, and a region inside
/// it.
const INDEX: &str = r#"{"v":1,"f":["src/lib.rs"],"x":[{"k":"bang","n":"outer","d":0,"c":[0,40,49],"p":null},{"k":"bang","n":"inner","d":0,"c":[0,10,20],"p":0}],"d":[{"k":"rules","p":"outer","c":"probe","s":[0,0,30],"i":"text ab"}],"r":[{"x":1,"k":"e","m":0,"h":"h0"},{"x":1,"k":"e","m":1,"o":0,"h":"h1"}],"u":[],"l":0,"us":5}"#;

#[test]
fn the_reader_gives_the_index_and_reads_the_code_of_a_named_region_only() {
    let folder = std::env::temp_dir().join(format!("semilla-core-macros-{}", std::process::id()));
    std::fs::create_dir_all(&folder).expect("the folder is made");
    let index = folder.join("probe.lib.1.macros.json");
    std::fs::write(&index, INDEX).expect("the index is written");
    let code = "{\"m\":0,\"t\":\"/*<0*/ /*<1*/5 * 3/*1>*/ - 1/*0>*/\",\"n\":[[\"e\",1,1,\"d\",[0,10,20]],[\"e\",1,null,\"a\",[0,45,48]],[\"n\",1,1,\"d\",[0,12,13],0]]}\n{\"m\":7,\"t\":\"x\",\"n\":[]}\n";
    std::fs::write(folder.join("probe.lib.1.macros.nodes"), code).expect("the code is written");
    let record = MacroRecord::read(&index).expect("the index parses");
    assert_eq!(record.chain(1), [0, 1]);
    assert_eq!(record.outermost().map(|region| region.m).collect::<Vec<_>>(), [0]);
    assert_eq!(record.file((0, 1, 2)), Some("src/lib.rs"));
    let codes = record.codes(&BTreeSet::from([0]));
    assert_eq!(codes.keys().copied().collect::<Vec<_>>(), [0]);
    let row = codes[&0].row(1).expect("the row of mark 1");
    assert_eq!(
        (row.relation(), row.context(), row.place(), row.target()),
        ("a", None, Some((0, 45, 48)), None)
    );
    // [R119-9] A name that the macro writes has the target that the resolver gives.
    assert_eq!(codes[&0].row(2).and_then(super::Row::target), Some(0));
    // A mark of no line gives no code; a text that is not an index gives no record.
    assert!(record.codes(&BTreeSet::from([1])).is_empty());
    assert!(MacroRecord::parse("{\"f\":[]}", folder.join("none")).is_none());
    let _ = std::fs::remove_dir_all(&folder);
}
