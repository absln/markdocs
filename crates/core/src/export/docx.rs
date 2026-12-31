//! Word `.docx` 导出：单向生成 OOXML（zip + XML），只覆盖常用子集：
//! 标题 / 段落 / 粗斜体删除线 / 行内代码 / 链接 / 列表（含任务框）/ 表格 / 图片 / 代码块 / 引用 / 分隔线 / 脚注。
//!
//! 刻意**不追原 Word 的页眉页脚、OMML 公式、样式继承保真**——"打开 Word → 落盘同名 `.md` 编辑 →
//! 导出 Word"这条往返里，`.md` 是唯一权威源，导出物是每次重新生成的投影，不要求逐字节还原原 Word。
//! 公式块与行内公式按 LaTeX 原文（`$$…$$` / `$…$`）输出，交给用户在 Word 里自行处理。
//!
//! 与 HTML/EPUB 共用 `segments_of` 的同一份行内切分与 `bundle_images` 的图片映射，
//! 未命中的图片整张略去（告警由 `check_book` 列），包内不引用不存在的资源。

use std::collections::{BTreeMap, HashMap};
use std::io::{Cursor, Write};

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use super::book::{BundledImages, bundle_images, ext_for, safe_stem, wiki_spans};
use super::{Book, Chapter, ExportBundle, SegmentKind, alt_of, escape, segments_of};
use crate::model::{Block, BlockKind, Style, Table};

const REL_BASE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

// 版面：A4、左右各 1 英寸边距；正文 12pt 宋体、1.5 倍行距
const DOCX_STYLES: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
<w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="Calibri" w:hAnsi="Calibri" w:eastAsia="宋体" w:cs="Calibri"/><w:sz w:val="24"/><w:szCs w:val="24"/><w:lang w:val="en-US" w:eastAsia="zh-CN"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after="120" w:line="360" w:lineRule="auto"/></w:pPr></w:pPrDefault></w:docDefaults>
<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:qFormat/><w:pPr><w:spacing w:after="120" w:line="360" w:lineRule="auto"/></w:pPr></w:style>
<w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:pPr><w:keepNext/><w:spacing w:before="360" w:after="180"/><w:outlineLvl w:val="0"/></w:pPr><w:rPr><w:b/><w:sz w:val="32"/><w:szCs w:val="32"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="Heading2"><w:name w:val="heading 2"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:pPr><w:keepNext/><w:spacing w:before="300" w:after="140"/><w:outlineLvl w:val="1"/></w:pPr><w:rPr><w:b/><w:sz w:val="28"/><w:szCs w:val="28"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="Heading3"><w:name w:val="heading 3"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:pPr><w:keepNext/><w:spacing w:before="260" w:after="120"/><w:outlineLvl w:val="2"/></w:pPr><w:rPr><w:b/><w:sz w:val="26"/><w:szCs w:val="26"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="Heading4"><w:name w:val="heading 4"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:pPr><w:keepNext/><w:spacing w:before="240" w:after="120"/><w:outlineLvl w:val="3"/></w:pPr><w:rPr><w:b/><w:sz w:val="24"/><w:szCs w:val="24"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="Heading5"><w:name w:val="heading 5"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:pPr><w:keepNext/><w:spacing w:before="220" w:after="100"/><w:outlineLvl w:val="4"/></w:pPr><w:rPr><w:b/><w:sz w:val="22"/><w:szCs w:val="22"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="Heading6"><w:name w:val="heading 6"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:pPr><w:keepNext/><w:spacing w:before="220" w:after="100"/><w:outlineLvl w:val="5"/></w:pPr><w:rPr><w:b/><w:sz w:val="22"/><w:szCs w:val="22"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="Quote"><w:name w:val="Quote"/><w:basedOn w:val="Normal"/><w:pPr><w:ind w:left="420" w:right="420"/></w:pPr><w:rPr><w:i/><w:color w:val="5B5B63"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="Code"><w:name w:val="Code"/><w:basedOn w:val="Normal"/><w:pPr><w:shd w:val="clear" w:color="auto" w:fill="F3F3F3"/><w:spacing w:before="60" w:after="120" w:line="260" w:lineRule="auto"/><w:ind w:left="240" w:right="240"/></w:pPr><w:rPr><w:rFonts w:ascii="Consolas" w:hAnsi="Consolas" w:eastAsia="宋体"/><w:sz w:val="19"/><w:szCs w:val="19"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="ListParagraph"><w:name w:val="List Paragraph"/><w:basedOn w:val="Normal"/><w:pPr><w:spacing w:after="60"/></w:pPr></w:style>
<w:style w:type="character" w:styleId="Hyperlink"><w:name w:val="Hyperlink"/><w:rPr><w:color w:val="1A73E8"/><w:u w:val="single"/></w:rPr></w:style>
</w:styles>
"#;

const EMU_PER_PX: f32 = 9525.0;
/// 版心宽约 15.9cm，块级图最大取 15cm，留一点余地
const MAX_BLOCK_EMU: i64 = 5_400_000;
const DEFAULT_BLOCK_EMU: (i64, i64) = (4_600_000, 2_900_000);
const MAX_INLINE_EMU: i64 = 2_000_000;

pub(crate) fn build(book: &Book) -> ExportBundle {
    let images = bundle_images(book);

    let synthetic: Option<Vec<Chapter>> = if book.chapters.is_empty() {
        Some(vec![Chapter::new(
            book.effective_title(),
            std::path::PathBuf::new(),
            crate::model::Document::new(),
        )])
    } else {
        None
    };
    let chapters: &[Chapter] = synthetic.as_deref().unwrap_or(&book.chapters);

    let mut b = Builder {
        images: &images,
        blocks_xml: String::new(),
        rels: Vec::new(),
        next_rid: 1,
        image_rids: HashMap::new(),
        hyperlink_rids: HashMap::new(),
        next_docpr: 1,
        ordered_nums: Vec::new(),
        next_num: 2,
        prev_was_ordered: false,
    };
    b.add_rel(&format!("{REL_BASE}/styles"), "styles.xml", false);
    b.add_rel(&format!("{REL_BASE}/numbering"), "numbering.xml", false);

    for (i, ch) in chapters.iter().enumerate() {
        if i > 0 {
            // 章与章之间分页
            b.blocks_xml
                .push_str("<w:p><w:r><w:br w:type=\"page\"/></w:r></w:p>\n");
        }
        let title = ch.display_title(i);
        let starts_with_title = ch
            .doc
            .blocks
            .iter()
            .find(|blk| !blk.text.trim().is_empty() || !matches!(blk.kind, BlockKind::LinkDef))
            .map(|blk| matches!(blk.kind, BlockKind::Heading(_)) && blk.text.trim() == title.trim())
            .unwrap_or(false);
        if !starts_with_title {
            let run = b.run_xml(&title, Style::PLAIN, None, false);
            b.blocks_xml.push_str(&format!(
                "<w:p><w:pPr><w:pStyle w:val=\"Heading1\"/></w:pPr>{run}</w:p>\n"
            ));
        }
        for block in &ch.doc.blocks {
            b.render_block(block);
        }
    }

    let title = book.effective_title();
    let author = book.effective_author();
    let document = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" \
xmlns:r=\"{REL_BASE}\" \
xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" \
xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" \
xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\">\n\
<w:body>\n{body}\
<w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/><w:pgMar w:top=\"1440\" w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\" w:header=\"720\" w:footer=\"720\" w:gutter=\"0\"/></w:sectPr>\n\
</w:body>\n</w:document>\n",
        body = b.blocks_xml
    );

    // [Content_Types].xml：xml/rels + 每种图片扩展名各一条 Default + 各部件 Override
    let mut exts: BTreeMap<String, String> = BTreeMap::new();
    for asset in &images.assets {
        exts.entry(ext_for(&asset.asset))
            .or_insert_with(|| asset.mime.clone());
    }
    let mut content_types = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\n\
<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\n\
<Default Extension=\"xml\" ContentType=\"application/xml\"/>\n",
    );
    for (ext, mime) in &exts {
        content_types.push_str(&format!(
            "<Default Extension=\"{}\" ContentType=\"{}\"/>\n",
            escape(ext),
            escape(mime)
        ));
    }
    content_types.push_str(
        "<Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/>\n\
<Override PartName=\"/word/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml\"/>\n\
<Override PartName=\"/word/numbering.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml\"/>\n\
<Override PartName=\"/docProps/core.xml\" ContentType=\"application/vnd.openxmlformats-package.core-properties+xml\"/>\n\
</Types>\n",
    );

    let root_rels = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\n\
<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"word/document.xml\"/>\n\
<Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties\" Target=\"docProps/core.xml\"/>\n\
</Relationships>\n";

    let document_rels = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\n{}\n</Relationships>\n",
        b.rels.join("\n")
    );

    let core = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
<cp:coreProperties xmlns:cp=\"http://schemas.openxmlformats.org/package/2006/metadata/core-properties\" \
xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:dcterms=\"http://purl.org/dc/terms/\" \
xmlns:dcmitype=\"http://purl.org/dc/dcmitype/\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\">\
<dc:title>{}</dc:title><dc:creator>{}</dc:creator><cp:lastModifiedBy>MarkDocs</cp:lastModifiedBy>\
</cp:coreProperties>\n",
        escape(&title),
        escape(&author)
    );

    let numbering = numbering_xml(&b.ordered_nums);

    let mut entries: Vec<(String, Vec<u8>)> = vec![
        (
            "[Content_Types].xml".to_string(),
            content_types.into_bytes(),
        ),
        ("_rels/.rels".to_string(), root_rels.as_bytes().to_vec()),
        ("docProps/core.xml".to_string(), core.into_bytes()),
        ("word/document.xml".to_string(), document.into_bytes()),
        (
            "word/styles.xml".to_string(),
            DOCX_STYLES.as_bytes().to_vec(),
        ),
        ("word/numbering.xml".to_string(), numbering.into_bytes()),
        (
            "word/_rels/document.xml.rels".to_string(),
            document_rels.into_bytes(),
        ),
    ];
    for asset in &images.assets {
        entries.push((format!("word/media/{}", asset.asset), asset.bytes.clone()));
    }

    let file_name = format!("{}.docx", safe_stem(&title));
    let mut out = ExportBundle::default();
    match pack_docx(entries) {
        Ok(bytes) => out.push(file_name, bytes),
        Err(e) => {
            out.push(file_name, Vec::new());
            out.warnings.push(e);
        }
    }
    out
}

struct Builder<'a> {
    images: &'a BundledImages,
    blocks_xml: String,
    rels: Vec<String>,
    next_rid: usize,
    image_rids: HashMap<usize, String>,
    hyperlink_rids: HashMap<String, String>,
    next_docpr: u32,
    ordered_nums: Vec<u32>,
    next_num: u32,
    prev_was_ordered: bool,
}

impl<'a> Builder<'a> {
    fn add_rel(&mut self, ty: &str, target: &str, external: bool) -> String {
        let rid = format!("rId{}", self.next_rid);
        self.next_rid += 1;
        let mode = if external {
            " TargetMode=\"External\""
        } else {
            ""
        };
        self.rels.push(format!(
            "<Relationship Id=\"{rid}\" Type=\"{ty}\" Target=\"{}\"{mode}/>",
            escape(target)
        ));
        rid
    }

    fn image_rid(&mut self, asset_idx: usize) -> String {
        if let Some(rid) = self.image_rids.get(&asset_idx) {
            return rid.clone();
        }
        let asset = self.images.assets[asset_idx].asset.clone();
        let rid = self.add_rel(
            &format!("{REL_BASE}/image"),
            &format!("media/{asset}"),
            false,
        );
        self.image_rids.insert(asset_idx, rid.clone());
        rid
    }

    fn hyperlink_rid(&mut self, href: &str) -> String {
        if let Some(rid) = self.hyperlink_rids.get(href) {
            return rid.clone();
        }
        let rid = self.add_rel(&format!("{REL_BASE}/hyperlink"), href, true);
        self.hyperlink_rids.insert(href.to_string(), rid.clone());
        rid
    }

    fn drawing_run(&mut self, asset_idx: usize, cx: i64, cy: i64, descr: &str) -> String {
        let rid = self.image_rid(asset_idx);
        let asset_name = self.images.assets[asset_idx].asset.clone();
        let id = self.next_docpr;
        self.next_docpr += 1;
        let name = format!("Picture {id}");
        let descr = if descr.trim().is_empty() {
            asset_name.clone()
        } else {
            descr.to_string()
        };
        format!(
            "<w:r><w:drawing><wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\">\
<wp:extent cx=\"{cx}\" cy=\"{cy}\"/><wp:docPr id=\"{id}\" name=\"{}\" descr=\"{}\"/>\
<wp:cNvGraphicFramePr><a:graphicFrameLocks noChangeAspect=\"1\"/></wp:cNvGraphicFramePr>\
<a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\">\
<pic:pic><pic:nvPicPr><pic:cNvPr id=\"{id}\" name=\"{}\"/><pic:cNvPicPr/></pic:nvPicPr>\
<pic:blipFill><a:blip r:embed=\"{rid}\"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill>\
<pic:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm>\
<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></pic:spPr></pic:pic>\
</a:graphicData></a:graphic></wp:inline></w:drawing></w:r>",
            escape(&name),
            escape(&descr),
            escape(&name)
        )
    }

    /// 单个 run：样式 / 上标 / 超链接（`<w:hyperlink>` 包一层）/ 换行 → `<w:br/>`。
    fn run_xml(&mut self, text: &str, style: Style, link: Option<&str>, sup: bool) -> String {
        if text.is_empty() {
            return String::new();
        }
        let mut rpr = String::new();
        if link.is_some() {
            rpr.push_str("<w:rStyle w:val=\"Hyperlink\"/>");
        }
        if style.code {
            rpr.push_str("<w:rFonts w:ascii=\"Consolas\" w:hAnsi=\"Consolas\" w:cs=\"Consolas\"/>");
        }
        if style.bold {
            rpr.push_str("<w:b/>");
        }
        if style.italic {
            rpr.push_str("<w:i/>");
        }
        if style.strike {
            rpr.push_str("<w:strike/>");
        }
        if style.code {
            rpr.push_str("<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"F0EEEA\"/>");
        }
        if sup {
            rpr.push_str("<w:vertAlign w:val=\"superscript\"/>");
        }
        let rpr = if rpr.is_empty() {
            String::new()
        } else {
            format!("<w:rPr>{rpr}</w:rPr>")
        };
        let run = format!("<w:r>{rpr}{}</w:r>", text_with_breaks(text));
        match link {
            Some(href) => {
                let rid = self.hyperlink_rid(href);
                format!("<w:hyperlink r:id=\"{rid}\">{run}</w:hyperlink>")
            }
            None => run,
        }
    }

    fn inline_runs_xml(&mut self, b: &Block, force_bold: bool) -> String {
        let mut out = String::new();
        // 相邻、同样式、同链接（或都无链接）的纯文本先攒到一起，避免成稿里被切成碎片 run
        let mut pending: Option<(String, Style, Option<String>)> = None;
        for seg in segments_of(b) {
            let mut style = seg.style;
            if force_bold {
                style.bold = true;
            }
            match &seg.kind {
                SegmentKind::Text { start, end } => {
                    let raw = b.text.get(*start..*end).unwrap_or("");
                    if raw.is_empty() {
                        continue;
                    }
                    let href = seg
                        .link
                        .and_then(|i| b.links.get(i))
                        .filter(|l| !matches!(l.kind, crate::model::LinkKind::Wiki))
                        .map(|l| l.href.clone());
                    // DOCX 不做包内锚点：wiki 只保留可读显示文字（不把 `[[ ]]` 括号带进成稿）
                    let text = if style.code {
                        raw.to_string()
                    } else {
                        strip_wiki(raw)
                    };
                    match &mut pending {
                        Some((t, s, h)) if *s == style && *h == href => t.push_str(&text),
                        _ => {
                            if let Some((t, s, h)) = pending.take() {
                                out.push_str(&self.run_xml(&t, s, h.as_deref(), false));
                            }
                            pending = Some((text, style, href));
                        }
                    }
                }
                SegmentKind::Image(i) => {
                    if let Some((t, s, h)) = pending.take() {
                        out.push_str(&self.run_xml(&t, s, h.as_deref(), false));
                    }
                    let Some(img) = b.images.get(*i) else {
                        continue;
                    };
                    let Some(asset_idx) = self.images.by_url.get(&img.url).copied() else {
                        continue;
                    };
                    let (cx, cy) = inline_image_extent(img.size);
                    out.push_str(&self.drawing_run(asset_idx, cx, cy, "行内图片"));
                }
                SegmentKind::Footnote(i) => {
                    if let Some((t, s, h)) = pending.take() {
                        out.push_str(&self.run_xml(&t, s, h.as_deref(), false));
                    }
                    let Some((start, end, label)) = b.footnotes.get(*i) else {
                        continue;
                    };
                    if end > start {
                        out.push_str(&self.run_xml(label, Style::PLAIN, None, true));
                    }
                }
                SegmentKind::InlineMath(i) => {
                    let Some((_, src)) = b.inline_math.get(*i) else {
                        continue;
                    };
                    match &mut pending {
                        Some((t, s, h)) if *s == style && h.is_none() => {
                            t.push_str(&format!("${src}$"))
                        }
                        _ => {
                            if let Some((t, s, h)) = pending.take() {
                                out.push_str(&self.run_xml(&t, s, h.as_deref(), false));
                            }
                            pending = Some((format!("${src}$"), style, None));
                        }
                    }
                }
            }
        }
        if let Some((t, s, h)) = pending.take() {
            out.push_str(&self.run_xml(&t, s, h.as_deref(), false));
        }
        out
    }

    fn render_block(&mut self, b: &Block) {
        match &b.kind {
            BlockKind::Heading(level) => {
                let lv = (*level).clamp(1, 6);
                let runs = self.inline_runs_xml(b, false);
                self.blocks_xml.push_str(&format!(
                    "<w:p><w:pPr><w:pStyle w:val=\"Heading{lv}\"/></w:pPr>{runs}</w:p>\n"
                ));
                self.prev_was_ordered = false;
            }
            BlockKind::Paragraph => {
                let runs = self.inline_runs_xml(b, false);
                self.blocks_xml.push_str(&format!("<w:p>{runs}</w:p>\n"));
                self.prev_was_ordered = false;
            }
            BlockKind::Quote => {
                let runs = self.inline_runs_xml(b, false);
                self.blocks_xml.push_str(&format!(
                    "<w:p><w:pPr><w:pStyle w:val=\"Quote\"/></w:pPr>{runs}</w:p>\n"
                ));
                self.prev_was_ordered = false;
            }
            // 提示块的标题行：用引用样式 + 加粗，文字是本地化的名字
            BlockKind::Callout(_) => {
                let title = crate::inline::callout_title(b);
                let runs = self.run_xml(
                    &title,
                    Style {
                        bold: true,
                        ..Style::PLAIN
                    },
                    None,
                    false,
                );
                self.blocks_xml.push_str(&format!(
                    "<w:p><w:pPr><w:pStyle w:val=\"Quote\"/></w:pPr>{runs}</w:p>\n"
                ));
                self.prev_was_ordered = false;
            }
            BlockKind::Bullet | BlockKind::Task(_) | BlockKind::Ordered(_) => {
                let is_ordered = matches!(b.kind, BlockKind::Ordered(_));
                let num_id = if is_ordered {
                    if !self.prev_was_ordered {
                        // 每个有序列表单独一个 numId，保证各自从 1 开始而不是全书连号
                        self.next_num += 1;
                        let id = self.next_num;
                        self.ordered_nums.push(id);
                        id
                    } else {
                        self.ordered_nums.last().copied().unwrap_or(3)
                    }
                } else {
                    1
                };
                let mut ppr = String::from("<w:pPr><w:pStyle w:val=\"ListParagraph\"/>");
                ppr.push_str(&format!(
                    "<w:numPr><w:ilvl w:val=\"0\"/><w:numId w:val=\"{num_id}\"/></w:numPr>"
                ));
                if b.indent > 0 {
                    let left = 720 + (b.indent as i64) * 360;
                    ppr.push_str(&format!("<w:ind w:left=\"{left}\" w:hanging=\"360\"/>"));
                }
                ppr.push_str("</w:pPr>");
                let mut runs = String::new();
                if let BlockKind::Task(checked) = b.kind {
                    let mark = if checked { "☑ " } else { "☐ " };
                    runs.push_str(&self.run_xml(mark, Style::PLAIN, None, false));
                }
                runs.push_str(&self.inline_runs_xml(b, false));
                self.blocks_xml
                    .push_str(&format!("<w:p>{ppr}{runs}</w:p>\n"));
                self.prev_was_ordered = is_ordered;
            }
            BlockKind::CodeFence(_lang) => {
                // 语言名不进 Word 样式，只保留等宽 + 底纹
                let text = b.text.trim_end_matches('\n');
                let runs = self.run_xml(text, Style::PLAIN.with_code(), None, false);
                self.blocks_xml.push_str(&format!(
                    "<w:p><w:pPr><w:pStyle w:val=\"Code\"/></w:pPr>{runs}</w:p>\n"
                ));
                self.prev_was_ordered = false;
            }
            BlockKind::ThematicBreak => {
                self.blocks_xml.push_str(
                    "<w:p><w:pPr><w:pBdr><w:bottom w:val=\"single\" w:sz=\"6\" w:space=\"1\" w:color=\"999999\"/></w:pBdr></w:pPr></w:p>\n",
                );
                self.prev_was_ordered = false;
            }
            BlockKind::Image => {
                let url = b.text.trim();
                let alt = alt_of(b);
                // 命中的图片才画；缺图由 check 告警，包内不留悬空引用
                if let Some(asset_idx) = self.images.by_url.get(url).copied() {
                    let (cx, cy) = block_image_extent(b.image);
                    let drawing = self.drawing_run(asset_idx, cx, cy, &alt);
                    self.blocks_xml.push_str(&format!(
                        "<w:p><w:pPr><w:jc w:val=\"center\"/></w:pPr>{drawing}</w:p>\n"
                    ));
                }
                self.prev_was_ordered = false;
            }
            BlockKind::Math => {
                // 公式按 LaTeX 原文占位；Word 里不转 OMML（单向子集，不追公式保真）
                let runs = self.run_xml(
                    &format!("$$ {} $$", b.text.trim()),
                    Style::PLAIN.with_code(),
                    None,
                    false,
                );
                self.blocks_xml.push_str(&format!(
                    "<w:p><w:pPr><w:pStyle w:val=\"Code\"/></w:pPr>{runs}</w:p>\n"
                ));
                self.prev_was_ordered = false;
            }
            BlockKind::Table => {
                if let Some(t) = &b.table {
                    let xml = self.table_xml(t);
                    self.blocks_xml.push_str(&xml);
                }
                self.prev_was_ordered = false;
            }
            BlockKind::FootnoteDef => {
                let label = b
                    .footnotes
                    .first()
                    .map(|(_, _, l)| l.clone())
                    .unwrap_or_default();
                let mut runs = String::new();
                if !label.is_empty() {
                    runs.push_str(&self.run_xml(&label, Style::PLAIN, None, true));
                    runs.push_str(&self.run_xml(" ", Style::PLAIN, None, false));
                }
                runs.push_str(&self.inline_runs_xml(b, false));
                self.blocks_xml.push_str(&format!(
                    "<w:p><w:pPr><w:pStyle w:val=\"Quote\"/></w:pPr>{runs}</w:p>\n"
                ));
                self.prev_was_ordered = false;
            }
            BlockKind::LinkDef => {
                self.prev_was_ordered = false;
            }
            // 原文块（我们认不出的扩展语法）：按等宽纯文本落进 Word，
            // 标记原样保留，不让用户在成稿里丢掉写过的内容
            BlockKind::Raw => {
                let runs = self.run_xml(&b.text, Style::PLAIN, None, true);
                self.blocks_xml.push_str(&format!("<w:p>{runs}</w:p>\n"));
                self.prev_was_ordered = false;
            }
        }
    }

    fn table_xml(&mut self, t: &Table) -> String {
        let cols = t.cols();
        if cols == 0 {
            return String::new();
        }
        let mut out =
            String::from("<w:tbl><w:tblPr><w:tblW w:w=\"5000\" w:type=\"pct\"/><w:tblBorders>");
        for side in ["top", "left", "bottom", "right", "insideH", "insideV"] {
            out.push_str(&format!(
                "<w:{side} w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"BFBFBF\"/>"
            ));
        }
        out.push_str("</w:tblBorders></w:tblPr><w:tblGrid>");
        let width = 9000 / cols as i64;
        for _ in 0..cols {
            out.push_str(&format!("<w:gridCol w:w=\"{width}\"/>"));
        }
        out.push_str("</w:tblGrid>\n");
        let rows_total = 1 + t.rows.len();
        for r in 0..rows_total {
            out.push_str("<w:tr>");
            if r == 0 {
                out.push_str("<w:trPr><w:tblHeader/></w:trPr>");
            }
            for c in 0..cols {
                let runs = self.cell_runs(t.cell(r, c), r == 0);
                out.push_str("<w:tc><w:tcPr><w:tcW w:w=\"0\" w:type=\"auto\"/></w:tcPr>");
                out.push_str(&format!("<w:p>{runs}</w:p></w:tc>"));
            }
            out.push_str("</w:tr>\n");
        }
        out.push_str("</w:tbl>\n");
        out
    }

    fn cell_runs(&mut self, text: &str, header: bool) -> String {
        if text.is_empty() {
            return String::new();
        }
        let inl = crate::inline::parse(text);
        let mut block = Block::new(0, BlockKind::Paragraph, inl.text);
        block.runs = inl.runs;
        block.links = inl.links;
        block.images = inl.images;
        block.footnotes = inl.footnotes;
        self.inline_runs_xml(&block, header)
    }
}

fn numbering_xml(ordered_nums: &[u32]) -> String {
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
<w:numbering xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\n\
<w:abstractNum w:abstractNumId=\"0\"><w:lvl w:ilvl=\"0\"><w:start w:val=\"1\"/><w:numFmt w:val=\"bullet\"/><w:lvlText w:val=\"•\"/><w:lvlJc w:val=\"left\"/><w:pPr><w:ind w:left=\"720\" w:hanging=\"360\"/></w:pPr><w:rPr><w:rFonts w:ascii=\"Symbol\" w:hAnsi=\"Symbol\" w:hint=\"default\"/></w:rPr></w:lvl></w:abstractNum>\n\
<w:abstractNum w:abstractNumId=\"1\"><w:lvl w:ilvl=\"0\"><w:start w:val=\"1\"/><w:numFmt w:val=\"decimal\"/><w:lvlText w:val=\"%1.\"/><w:lvlJc w:val=\"left\"/><w:pPr><w:ind w:left=\"720\" w:hanging=\"360\"/></w:pPr></w:lvl></w:abstractNum>\n\
<w:num w:numId=\"1\"><w:abstractNumId w:val=\"0\"/></w:num>\n",
    );
    for &id in ordered_nums {
        out.push_str(&format!(
            "<w:num w:numId=\"{id}\"><w:abstractNumId w:val=\"1\"/><w:lvlOverride w:ilvl=\"0\"><w:startOverride w:val=\"1\"/></w:lvlOverride></w:num>\n"
        ));
    }
    out.push_str("</w:numbering>\n");
    out
}

fn block_image_extent(dims: Option<(f32, f32)>) -> (i64, i64) {
    let (w, h) = match dims {
        Some((w, h)) if w > 0.0 && h > 0.0 => (w, h),
        _ => return DEFAULT_BLOCK_EMU,
    };
    let mut cx = (w * EMU_PER_PX) as i64;
    let mut cy = (h * EMU_PER_PX) as i64;
    if cx > MAX_BLOCK_EMU {
        cy = (cy as f64 * MAX_BLOCK_EMU as f64 / cx as f64) as i64;
        cx = MAX_BLOCK_EMU;
    }
    (cx.max(1), cy.max(1))
}

fn inline_image_extent(dims: Option<(f32, f32)>) -> (i64, i64) {
    let (w, h) = match dims {
        Some((w, h)) if w > 0.0 && h > 0.0 => (w, h),
        _ => (24.0, 24.0),
    };
    let mut cx = (w * EMU_PER_PX) as i64;
    let mut cy = (h * EMU_PER_PX) as i64;
    if cx > MAX_INLINE_EMU {
        cy = (cy as f64 * MAX_INLINE_EMU as f64 / cx as f64) as i64;
        cx = MAX_INLINE_EMU;
    }
    (cx.max(1), cy.max(1))
}

/// 文本 → `<w:t>` 序列（`\n` 变 `<w:br/>`，保留首尾空格）。
fn text_with_breaks(text: &str) -> String {
    let mut out = String::new();
    let mut first = true;
    for line in text.split('\n') {
        if !first {
            out.push_str("<w:br/>");
        }
        first = false;
        if !line.is_empty() {
            out.push_str(&format!(
                "<w:t xml:space=\"preserve\">{}</w:t>",
                escape(line)
            ));
        }
    }
    out
}

fn strip_wiki(raw: &str) -> String {
    let spans = wiki_spans(raw);
    if spans.is_empty() {
        return raw.to_string();
    }
    let mut out = String::new();
    let mut pos = 0usize;
    for sp in spans {
        out.push_str(&raw[pos..sp.start]);
        out.push_str(&sp.display);
        pos = sp.end;
    }
    out.push_str(&raw[pos..]);
    out
}

fn pack_docx(entries: Vec<(String, Vec<u8>)>) -> Result<Vec<u8>, String> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in entries {
        // 可复现构建（golden 快照跨平台一致）：zip crate 默认按编译目标写 host system
        // 与属性位（Windows=Dos+DOS 位，Unix/mac=Unix+权限位），显式钉死为 Unix+0o644。
        let opts = SimpleFileOptions::default()
            .compression_method(CompressionMethod::Deflated)
            .system(zip::System::Unix)
            .unix_permissions(0o644);
        zip.start_file(name.as_str(), opts)
            .map_err(|e| format!("DOCX 打包失败：{e}"))?;
        zip.write_all(&data)
            .map_err(|e| format!("DOCX 打包失败：{e}"))?;
    }
    let cursor = zip.finish().map_err(|e| format!("DOCX 打包失败：{e}"))?;
    Ok(cursor.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::export::{Target, build_bundle};
    use std::io::Read;

    fn unzip(bytes: &[u8]) -> BTreeMap<String, Vec<u8>> {
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes.to_vec())).unwrap();
        let mut out = BTreeMap::new();
        for i in 0..archive.len() {
            let mut f = archive.by_index(i).unwrap();
            let name = f.name().unwrap().to_string();
            let mut data = Vec::new();
            f.read_to_end(&mut data).unwrap();
            out.insert(name, data);
        }
        out
    }

    fn text(zip: &BTreeMap<String, Vec<u8>>, name: &str) -> String {
        String::from_utf8(
            zip.get(name)
                .unwrap_or_else(|| panic!("缺少 {name}"))
                .clone(),
        )
        .unwrap()
    }

    fn sample_book() -> Book {
        let mut book = Book::new("仙坪谷").with_author("测试作者");
        book.push_chapter(
            "第一章 山雾",
            "01-山雾.md",
            "# 第一章 山雾\n\n普通 **粗** *斜* ~~删~~ `码` 与 [链接](https://example.com/?a=1&b=2)。\n\n\
- 无序\n- [x] 已办\n- [ ] 未办\n\n1. 一\n2. 二\n\n段落打断。\n\n1. 重新开始\n\n\
| 键 | 值 |\n|---|---|\n| `a` | **b** |\n\n![插图](./images/a.png)\n\n---\n\n```rust\nlet x = a < b;\n```\n\n见 [[02-旧桥|那座桥]]。\n",
        );
        book.push_chapter("第二章 旧桥", "02-旧桥.md", "没有标题的正文。\n");
        book.push_image("./images/a.png", b"\x89PNG fake".to_vec());
        book
    }

    #[test]
    fn docx_is_valid_zip_with_expected_parts() {
        let bundle = build(&sample_book());
        assert_eq!(bundle.files.len(), 1);
        assert_eq!(bundle.files[0].0, "仙坪谷.docx");
        let zip = unzip(&bundle.files[0].1);
        for part in [
            "[Content_Types].xml",
            "_rels/.rels",
            "docProps/core.xml",
            "word/document.xml",
            "word/styles.xml",
            "word/numbering.xml",
            "word/_rels/document.xml.rels",
            "word/media/a.png",
        ] {
            assert!(
                zip.contains_key(part),
                "缺少部件 {part}，实际：{:?}",
                zip.keys().collect::<Vec<_>>()
            );
        }
        let ct = text(&zip, "[Content_Types].xml");
        assert!(ct.contains("Extension=\"png\""), "{ct}");
        assert!(ct.contains("/word/document.xml"), "{ct}");
        let core = text(&zip, "docProps/core.xml");
        assert!(core.contains("<dc:title>仙坪谷</dc:title>"), "{core}");
        assert!(core.contains("<dc:creator>测试作者</dc:creator>"), "{core}");
    }

    #[test]
    fn document_has_headings_styles_lists_tables_lines_and_links() {
        let bundle = build(&sample_book());
        let zip = unzip(&bundle.files[0].1);
        let doc = text(&zip, "word/document.xml");
        // 标题 / 内联样式
        assert!(doc.contains("<w:pStyle w:val=\"Heading1\"/>"), "{doc}");
        assert!(
            doc.contains("<w:t xml:space=\"preserve\">第一章 山雾</w:t>"),
            "{doc}"
        );
        assert!(doc.contains("<w:b/>"), "{doc}");
        assert!(doc.contains("<w:i/>"), "{doc}");
        assert!(doc.contains("<w:strike/>"), "{doc}");
        assert!(doc.contains("<w:rFonts w:ascii=\"Consolas\""), "{doc}");
        // 转义
        assert!(doc.contains("a &lt; b"), "代码块里的 < 要转义");
        assert!(!doc.contains("<script"), "{}", &doc[..0]);
        // 超链接关系（& 在 XML 属性里转义）
        let rels = text(&zip, "word/_rels/document.xml.rels");
        assert!(rels.contains("TargetMode=\"External\""), "{rels}");
        assert!(
            rels.contains("Target=\"https://example.com/?a=1&amp;b=2\""),
            "{rels}"
        );
        assert!(doc.contains("<w:hyperlink r:id=\"rId"), "{doc}");
        // 列表：无序用 numId 1；两段有序列表各拿一个 numId，都带 startOverride
        assert!(doc.contains("<w:numId w:val=\"1\"/>"), "{doc}");
        let num_ids: Vec<u32> = doc
            .match_indices("<w:numId w:val=\"")
            .map(|(i, _)| {
                let rest = &doc[i + "<w:numId w:val=\"".len()..];
                rest[..rest.find('"').unwrap()].parse().unwrap()
            })
            .collect();
        assert!(num_ids.contains(&3), "{num_ids:?}");
        assert!(num_ids.contains(&4), "{num_ids:?}");
        let numbering = text(&zip, "word/numbering.xml");
        assert!(numbering.contains("<w:num w:numId=\"3\">"), "{numbering}");
        assert!(numbering.contains("<w:num w:numId=\"4\">"), "{numbering}");
        assert_eq!(
            numbering.matches("<w:startOverride").count(),
            2,
            "{numbering}"
        );
        // 任务框字形
        assert!(doc.contains("☑"), "{doc}");
        assert!(doc.contains("☐"), "{doc}");
        // 表格
        assert!(doc.contains("<w:tbl>"), "{doc}");
        assert!(doc.contains("<w:tblHeader/>"), "{doc}");
        assert_eq!(doc.matches("<w:tr>").count(), 2, "表头 + 1 数据行");
        // 分隔线底边框
        assert!(doc.contains("<w:pBdr><w:bottom"), "{doc}");
        // 章节间分页
        assert!(doc.contains("<w:br w:type=\"page\"/>"), "{doc}");
        // wiki 转显示文字，不带 `[[ ]]`
        assert!(doc.contains("见 那座桥。"), "{doc}");
        assert!(!doc.contains("[[02-旧桥"), "{doc}");
        // 第二章没有标题：补 Heading1
        assert!(doc.contains(">第二章 旧桥</w:t>"), "{doc}");
    }

    #[test]
    fn image_is_embedded_with_relationship() {
        let bundle = build(&sample_book());
        let zip = unzip(&bundle.files[0].1);
        let doc = text(&zip, "word/document.xml");
        assert!(doc.contains("<w:drawing>"), "{doc}");
        assert!(doc.contains("<a:blip r:embed=\"rId"), "{doc}");
        let rels = text(&zip, "word/_rels/document.xml.rels");
        assert!(rels.contains("relationships/image"), "{rels}");
        assert!(rels.contains("Target=\"media/a.png\""), "{rels}");
        assert_eq!(zip.get("word/media/a.png").unwrap(), b"\x89PNG fake");
        // 同图只建一条图片关系
        assert_eq!(rels.matches("relationships/image").count(), 1, "{rels}");
    }

    #[test]
    fn missing_image_is_dropped_and_warned() {
        let mut book = Book::new("t");
        book.push_chapter("一", "01.md", "![缺图](./nope.png)\n\n正文\n");
        let bundle = build_bundle(Target::Docx, &book);
        let zip = unzip(&bundle.files[0].1);
        let doc = text(&zip, "word/document.xml");
        assert!(!doc.contains("<w:drawing>"), "{doc}");
        assert!(!zip.keys().any(|k| k.starts_with("word/media/")));
        assert!(
            bundle.warnings.iter().any(|w| w.contains("缺图")),
            "{:?}",
            bundle.warnings
        );
    }

    #[test]
    fn empty_book_is_still_a_docx_with_title() {
        let book = Book::new("无章节");
        let bundle = build_bundle(Target::Docx, &book);
        let zip = unzip(&bundle.files[0].1);
        let doc = text(&zip, "word/document.xml");
        assert!(doc.contains("无章节"), "{doc}");
        assert!(bundle.warnings.iter().any(|w| w.contains("空书")));
    }

    #[test]
    fn text_with_breaks_preserves_spaces_and_breaks() {
        let s = text_with_breaks("a  b\nc");
        assert!(s.contains("xml:space=\"preserve\">a  b</w:t>"), "{s}");
        assert!(s.contains("<w:br/>"), "{s}");
        assert!(s.contains(">c</w:t>"), "{s}");
    }

    #[test]
    fn strip_wiki_keeps_display_text() {
        assert_eq!(strip_wiki("见 [[甲|A]] 与 [[乙]]。"), "见 A 与 乙。");
        assert_eq!(strip_wiki("没有链接"), "没有链接");
    }
}
