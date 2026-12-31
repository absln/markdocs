use markdocs_core::Editor;

#[test]
fn probe() {
    // 路径 A：这行围栏头重新解析能否保住 info
    let a = "```码`abc- \nx\n```\n";
    let e = Editor::from_markdown(a);
    println!("A roundtrip: {:?}", e.markdown());

    // 路径 B：段落文本里出现 ``` 开头的行（fuzz 场景）
    let b = "ab\n```码`abc- \n### tail\n";
    let e2 = Editor::from_markdown(b);
    println!(
        "B kinds: {:?}",
        e2.doc
            .blocks
            .iter()
            .map(|x| format!("{:?}", x.kind))
            .collect::<Vec<_>>()
    );
    println!("B md: {:?}", e2.markdown());
    let t1 = e2.document_text();
    let t2 = Editor::from_markdown(&t1).document_text();
    println!("B t1: {:?}", t1);
    println!("B t2: {:?}", t2);
}
