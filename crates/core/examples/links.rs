// 打印每块的 kind / 文本 / 链接，排查引用式与裸地址解析用。
use markdocs_core::inline;

fn main() {
    let path = std::env::args().nth(1).expect("用法：links <file.md>");
    let src = std::fs::read_to_string(&path).unwrap();
    for (i, (kind, inl, _raw)) in inline::parse_document(&src).iter().enumerate() {
        println!("块{i}: {kind:?} text={:?}", inl.text);
        for l in &inl.links {
            println!(
                "    link {:?} [{}..{}] = {:?}",
                l.kind,
                l.start,
                l.end,
                &inl.text[l.start..l.end]
            );
        }
    }
    let defs = inline::collect_defs(&src);
    println!("defs = {defs:?}");
}
