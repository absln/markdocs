//! 视图层：一帧要画什么，以及怎么画。
//!
//! `FramePlan` 是「这一帧可见的块 + 每行的字节区间」，`DocElement` 负责在
//! prepaint 里把文本量宽成 `Piece`（断行结果缓存在 core 的 `layout` 里），
//! 在 paint 里按 `Piece` 把字形、选区、光标、图片、表格挨个画出来。
//! 这里只依赖 `doc`/`editor` 的只读状态，改不了文档。

use std::ops::Range;

use gpui::{
    Bounds, Element, ElementId, FontWeight, GlobalElementId, LayoutId, PaintQuad, Pixels, Point,
    ShapedLine, TextRun, Window, fill, point, px, quad, relative, size,
};

use markdocs_core::layout::{Metrics, Piece};
use markdocs_core::model::{BlockKind, Style as MdStyle};

use crate::*;

/// 排查「改窗口尺寸后正文变空白」：窗口尺寸一变就往日志里记一行排版状态。
/// 只在 `MARKDOCS_NETLOG=1` 时生效，平时零成本。
fn log_size_once(
    w: f32,
    h: f32,
    avail: f32,
    max_width: f32,
    blocks: usize,
    total: f64,
    scroll: f64,
) {
    use std::io::Write;
    use std::sync::{Mutex, OnceLock};
    static LAST: OnceLock<Mutex<(i32, i32)>> = OnceLock::new();
    let last = LAST.get_or_init(|| Mutex::new((0, 0)));
    let mut guard = last.lock().unwrap_or_else(|e| e.into_inner());
    let key = (w.round() as i32, h.round() as i32);
    if *guard == key {
        return;
    }
    *guard = key;
    let path = std::env::temp_dir().join("markdocs-size.log");
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(
            f,
            "size={w:.1}x{h:.1} avail={avail:.1} max_width={max_width:.1} blocks={blocks} total={total:.1} scroll={scroll:.1}"
        );
    }
}

/// 视图层准备一帧所需的数据：可见块 + 每行的字节区间。
struct FramePlan {
    blocks: Vec<BlockRef>,
    /// 光标：第一枚是主光标（强调色），其余是副光标（淡一档）
    carets: Vec<CaretBox>,
    selection: Vec<SelBox>,
    /// 查找命中：(块, 字节区间, 是否当前命中)
    hits: Vec<(usize, Range<usize>, bool)>,
    /// 有待绘制的图片：(版心内左偏移, 块顶 y, 显示宽, 显示高, URL)
    images: Vec<(f32, f32, f32, f32, String)>,
    /// 行内公式：(版心内左偏移, 盒子顶 y, 盒子宽, 盒子高, LaTeX 源码)
    inline_maths: Vec<(f32, f32, f32, f32, String)>,
}

/// 一处可见文本行：字节区间 + 行顶相对块顶的偏移 + 行高 + 片段。
struct LineRef {
    range: Range<usize>,
    dy: f32,
    h: f32,
    /// 文本段 / 行内图片，各自带 x 偏移（相对版心左沿）
    pieces: Vec<Piece>,
}

impl LineRef {
    fn is_object(&self) -> bool {
        matches!(self.pieces.as_slice(), [Piece::Image { .. }])
    }
}

/// 查询串里的表格：网格 + 二维几何，绘制时按行列摆
#[derive(Clone)]
struct TableRef {
    grid: markdocs_core::model::Table,
    geo: markdocs_core::layout::TableLayout,
}

struct BlockRef {
    idx: usize,
    top: f32,
    /// 块高（含代码块头部）：左侧「+」按钮贴块顶/块底时用
    height: f32,
    kind: BlockKind,
    /// 嵌套层数：列表符号、勾选框要跟着正文一起右移（排版在 core 里做）
    indent: u8,
    text: String,
    runs: Vec<markdocs_core::model::Run>,
    /// 行内链接（源字节区间 + 目标）
    links: Vec<markdocs_core::model::InlineLink>,
    /// 脚注引用（源字节区间 + 标签）
    footnotes: Vec<(usize, usize, String)>,
    lines: Vec<LineRef>,
    /// 光标块要显示的语法标记（源字节位置 → 标记文本），其他块为空
    ghost: Vec<(usize, String)>,
    /// 块级前缀（`# ` 之类）单独拿出来：它不进排版，改在左边空白里画，
    /// 这样光标进出这一段时正文一个字都不会挪（列表/引用已经有符号，这里为空）
    lead: String,
    /// 自动标题编号（`1.2.3`）：同样不进排版，画在标题左侧的编号栏里
    number: Option<String>,
    /// 输入法还在组合中的串（源字节位置 → 拼音/候选字）。
    /// 它不在文档里，但要占宽度、要画出来，否则拼音会压在后面的文字上。
    ime: Option<(usize, String)>,
    lh: f32,
    /// 块顶到首行的头部高度（代码块的语言条，其他块为 0）
    header: f32,
    /// 这块是不是折叠着的代码块（折叠时 `lines` 为空，只画头部）
    folded: bool,
    /// 代码块围栏的语言原文（` ```rust ` → `rust`），写回和标签都用它
    fence_info: Option<String>,
    /// 行间公式的排版盒子（不在编辑态时有值，此时 `lines` 为空）
    math: Option<markdocs_core::math::MBox>,
    /// Mermaid 图（```mermaid 代码块，不在编辑态时有值）
    diagram: Option<markdocs_core::mermaid::DBox>,
    /// 表格块的网格与几何（其他块为 None）
    table: Option<TableRef>,
}

struct CaretBox {
    block: usize,
    byte: usize,
}

struct SelBox {
    block: usize,
    range: Range<usize>,
}

pub(crate) struct DocElement {
    pub(crate) view: Entity<MarkDocs>,
}

pub(crate) struct PrepaintState {
    /// (行顶 y, 版心内 x 偏移, 已 shape 的一段, 块类型)
    lines: Vec<(f32, f32, ShapedLine, BlockKind)>,
    markers: Vec<(f32, ShapedLine, f32)>,
    bgs: Vec<PaintQuad>,
    carets: Vec<PaintQuad>,
    selection: Vec<PaintQuad>,
    /// 查找命中高亮（黄色；当前命中橙色）
    hits: Vec<PaintQuad>,
    /// 任务列表的勾选框（窗口坐标）
    checks: Vec<PaintQuad>,
    /// Mermaid 图的折线/三角。`paint_path` 只能在 paint 阶段调用，
    /// 所以 prepaint 里先把 `Path` 构建好，paint 时按顺序刷出去
    paths: Vec<(gpui::Path, gpui::Background)>,
    /// 表格单元格：(行顶, 左沿, 已 shape 的文本, 行高)
    cells: Vec<(Pixels, Pixels, ShapedLine, f32)>,
    /// 勾选框内对勾的位置与字形
    check_marks: Vec<(Point<Pixels>, ShapedLine)>,
    /// 行内公式：(左沿, 盒子顶, 宽, 高, 源码)
    inline_maths: Vec<(Pixels, Pixels, f32, f32, String)>,
    caret_bounds: Option<Bounds<Pixels>>,
    /// (版心内左偏移, 块顶 y, 显示宽, 显示高, 位图；None 表示加载失败, 源 url)
    images: Vec<(f32, f32, f32, f32, Option<Arc<RenderImage>>, String)>,
    /// 远程图取不到时的占位框：(窗口坐标, 提示文字, url)。点它 = 重试
    image_fails: Vec<(Bounds<Pixels>, ShapedLine, String)>,
    /// 段落左侧入口：抓手与上下「+」的方框 + 字形
    gutter: Vec<(Bounds<Pixels>, ShapedLine)>,
}

/// 代码块头部显示的语言名：没写语言就叫「纯文本」（对齐 Typora 的说法）
fn fence_label(br: &BlockRef) -> String {
    br.fence_info
        .clone()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "纯文本".to_string())
}

/// 提示块竖条的颜色：复用现有配色，不为五种提示各加一个主题字段
pub(crate) fn callout_color(k: markdocs_core::model::CalloutKind) -> u32 {
    use markdocs_core::model::CalloutKind as K;
    match k {
        K::Note => th().accent,
        K::Tip => th().tok_str,
        K::Warning => th().tok_number,
        K::Caution => th().danger,
        K::Important => th().hit,
    }
}

/// 列表符号 / 引用竖线：块首行左侧的装饰，不参与文本偏移
fn marker_text(kind: BlockKind, indent: u8) -> Option<String> {
    match kind {
        BlockKind::Bullet => Some("•".to_string()),
        BlockKind::Ordered(n) => Some(format!("{n}.")),
        // 引用层数就是竖线条数：`> > x` 画两道（中间加细空格，否则糊成一条粗线）
        BlockKind::Quote => Some(format!("{}▌", "▌  ".repeat(indent as usize))),
        // 提示块：左侧一根竖条，颜色按类型区分（下面 shaping 时上色）
        BlockKind::Callout(_) => Some("▌  ".to_string()),
        // 任务列表的方框是画出来的（点击区域要能精确命中），不用文字代替
        _ => None,
    }
}

const CHECK_SIZE: f32 = 13.0;

/// 左侧「抓手 / +」的方框边长
const GUTTER_SIZE: f32 = 16.0;

/// 勾选框点中了哪一块：`task_boxes` 是每帧 prepaint 记下的窗口坐标矩形。
pub(crate) fn task_box_at(boxes: &[(usize, Bounds<Pixels>)], p: Point<Pixels>) -> Option<usize> {
    boxes
        .iter()
        .find(|(_, rect)| rect.contains(&p))
        .map(|(idx, _)| *idx)
}

/// 左侧「抓手 / +」点中了哪一个：`(块下标, 0 上+ / 1 下+ / 2 抓手)`
pub(crate) fn gutter_at(
    boxes: &[(usize, u8, Bounds<Pixels>)],
    p: Point<Pixels>,
) -> Option<(usize, u8)> {
    boxes
        .iter()
        .find(|(_, _, rect)| rect.contains(&p))
        .map(|(idx, kind, _)| (*idx, *kind))
}
pub(crate) fn grip_at(
    boxes: &[(usize, usize, Bounds<Pixels>)],
    p: Point<Pixels>,
) -> Option<(usize, usize)> {
    boxes
        .iter()
        .find(|(_, _, rect)| rect.contains(&p))
        .map(|(idx, col, _)| (*idx, *col))
}

/// 远程图占位框点中了哪一个：返回对应 url（点它 = 重试）
pub(crate) fn image_box_at(boxes: &[(Bounds<Pixels>, String)], p: Point<Pixels>) -> Option<String> {
    boxes
        .iter()
        .find(|(rect, _)| rect.contains(&p))
        .map(|(_, url)| url.clone())
}

impl Element for DocElement {
    type RequestLayoutState = ();
    type PrepaintState = PrepaintState;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = GpuiStyle::default();
        style.size.width = relative(1.0).into();
        style.size.height = relative(1.0).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _rl: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let view = self.view.clone();
        let plan = view.update(cx, |v, _| {
            v.last_bounds = Some(bounds);
            let bw = bounds.size.width.as_f32();
            let bh = bounds.size.height.as_f32();
            // 拖窗口/最大化途中会来一两帧 0 尺寸：这种帧不能拿去更新排版状态，
            // 否则「可见块 = 空」会被当成最终结果画出去，而且之后再没有脏标记，
            // 屏幕上就一直是空白。这里保留上一帧的视口高度，并排一次下一帧重画。
            let degenerate = bw < 1.0 || bh < 1.0;
            if degenerate {
                window.refresh();
            } else {
                v.editor.viewport_height = bh as f64;
            }
            // 窗口变窄/变宽时按实际可用宽度重排，避免文字溢出窗口
            let avail = (bw - 2.0 * MARGIN).clamp(280.0, CONTENT_WIDTH);
            v.editor.layout.set_max_width(avail, &v.editor.doc.blocks);
            if std::env::var_os("MARKDOCS_NETLOG").is_some() {
                log_size_once(
                    bw,
                    bh,
                    avail,
                    v.editor.layout.metrics().max_width,
                    v.editor.doc.blocks.len(),
                    v.editor.layout.total_height(),
                    v.editor.scroll,
                );
            }
            let mut visible = v.editor.visible();
            // 兜底：文档非空却一块都画不出来（排版表错位、滚动位置越过排过的底、
            // 视口高度还是 0），就地重排并把滚动位置拉回可见范围，宁可多排一次
            // 也不要给用户一片空白。
            if visible.is_empty() && !v.editor.doc.blocks.is_empty() {
                let n = v.editor.doc.blocks.len();
                v.editor.layout.invalidate_all(n);
                let vh = v.editor.viewport_height.max(1.0);
                let until = v.editor.scroll + vh;
                v.editor.layout.warm_until(&v.editor.doc.blocks, until);
                visible = v.editor.visible();
                if visible.is_empty() {
                    v.editor.scroll = 0.0;
                    visible = v.editor.visible();
                }
                if visible.is_empty() {
                    // 还是空（例如视口高度 0）：至少把当前块画出来，别留白屏
                    visible.push((0, 0.0));
                }
            }
            let active = v.editor.caret.block;
            // 自动标题编号：一次算全篇，块上按二分取（每块重算一次是 O(n²)）
            let numbers = if crate::persist::heading_numbers() {
                markdocs_core::numbering::headings(&v.editor.doc.blocks)
            } else {
                Vec::new()
            };
            let number_of = |idx: usize| {
                numbers
                    .binary_search_by_key(&idx, |n| n.0)
                    .ok()
                    .map(|i| numbers[i].1.clone())
            };
            let mut refs = Vec::new();
            let mut images: Vec<(f32, f32, f32, f32, String)> = Vec::new();
            let mut inline_maths: Vec<(f32, f32, f32, f32, String)> = Vec::new();

            for (idx, y) in visible {
                let block = v.editor.doc.blocks[idx].clone();
                let lh = fs() * theme::line_ratio() * Metrics::scale_for(block.kind);
                // 光标所在块要把 `**` `## ` 之类标记算进排版，才能和屏幕完全对上
                let mut ghost = if idx == active {
                    v.editor.caret_ghost()
                } else if theme::markup_always() {
                    // 「常显语法标记」：每段都把标记正文一起排进去
                    markdocs_core::inline::ghost_markers(&block)
                } else {
                    Vec::new()
                };
                // 块级前缀（`# `、`- `、`> `、`1. `）不参与排版：塞进正文会把整段文字右移，
                // 光标进出那一下就像「字跳了一下」。列表/引用本来就画了 •/竖线，直接丢掉；
                // 标题的前缀改到左边空白里画（`lead`），正文一个字都不动。
                let mut lead = String::new();
                if idx == active {
                    let prefix = markdocs_core::inline::block_prefix(block.kind);
                    if !prefix.is_empty() {
                        if let Some(i) = ghost.iter().position(|(p, s)| *p == 0 && *s == prefix) {
                            ghost.remove(i);
                            if marker_text(block.kind, block.indent).is_none() {
                                lead = prefix;
                            }
                        }
                    }
                }
                // 脚注定义行：永久显示一个灰色上标标签，读起来就是「¹  说明」
                if block.kind == BlockKind::FootnoteDef {
                    if let Some(sup) = block.footnotes.first().and_then(|(_, _, label)| {
                        markdocs_core::inline::footnote_superscript(label)
                    }) {
                        if !ghost.iter().any(|(p, _)| *p == 0) {
                            ghost.push((0usize, format!("{sup}  ")));
                            ghost.sort_by_key(|(p, _)| *p);
                        }
                    }
                }

                // 组合中的拼音也算进排版宽度：不这么做，拼音会直接压在后面的文字上。
                // 它只加宽度（layout_ghost），显示串里另有一段带下划线的真字符。
                let ime = if idx == active {
                    v.editor
                        .composition
                        .as_ref()
                        .filter(|s| !s.is_empty())
                        .map(|s| (v.editor.caret.byte, s.clone()))
                } else {
                    None
                };
                let layout_ghost = if let Some((at, s)) = &ime {
                    let mut g = ghost.clone();
                    g.push((*at, s.clone()));
                    g.sort_by_key(|(p, _)| *p);
                    g
                } else {
                    ghost.clone()
                };
                let layout = if idx == active {
                    // 光标在公式块里：按源码排版（`render_math = false`），
                    // 否则画出来的是公式、没有字可动。
                    // 自己排也要带上手动列宽，否则一进表格拖出来的宽度就没了
                    Arc::new(markdocs_core::layout::layout_block_cols(
                        &block,
                        v.editor.layout.metrics(),
                        &layout_ghost,
                        false,
                        v.editor.layout.col_widths(&block),
                    ))
                } else {
                    v.editor.layout.cache_peek(idx).cloned().unwrap_or_else(|| {
                        Arc::new(markdocs_core::layout::layout_block_cols(
                            &block,
                            v.editor.layout.metrics(),
                            &[],
                            true,
                            v.editor.layout.col_widths(&block),
                        ))
                    })
                };
                let mut dy = layout.header;
                let lines: Vec<LineRef> = layout
                    .lines
                    .iter()
                    .map(|l| {
                        let r = LineRef {
                            range: l.start..l.end,
                            dy,
                            h: l.h,
                            pieces: l.pieces.clone(),
                        };
                        dy += l.h;
                        r
                    })
                    .collect();
                // 图片块没有文本行，整块就是一个对象：宽度取排版算出的显示宽
                if block.kind == BlockKind::Image {
                    let w = layout.width;
                    let h = (layout.height - v.editor.layout.metrics().block_gap).max(1.0);
                    images.push((
                        0.0,
                        y as f32 - v.editor.scroll as f32,
                        w,
                        h,
                        block.text.clone(),
                    ));
                }
                // 行内图片 / 行内公式：逐个片段摆位置。独占一行的对象要补上下留白，
                // 和文字同行的对象贴着行底（baseline 对齐）
                let block_top = y as f32 - v.editor.scroll as f32;
                for lr in &lines {
                    let obj_line = lr.is_object();
                    for p in &lr.pieces {
                        if let Piece::Image { pos, x, w, h } = *p {
                            if let Some(im) = block.images.iter().find(|im| im.pos == pos) {
                                let top = if obj_line {
                                    block_top + lr.dy + markdocs_core::layout::OBJ_VGAP * 0.5
                                } else {
                                    block_top + lr.dy + (lr.h - h).max(0.0)
                                };
                                images.push((x, top, w, h, im.url.clone()));
                            } else if let Some((_, src)) =
                                block.inline_math.iter().find(|(p2, _)| *p2 == pos)
                            {
                                // 行内公式：垂直居中在这条行里，绘制时按源码现算字形
                                let top = if obj_line {
                                    block_top + lr.dy + markdocs_core::layout::OBJ_VGAP * 0.5
                                } else {
                                    block_top + lr.dy + (lr.h - h).max(0.0)
                                };
                                inline_maths.push((x, top, w, h, src.clone()));
                            }
                        }
                    }
                }
                refs.push(BlockRef {
                    idx,
                    height: layout.height as f32,
                    top: block_top,
                    kind: block.kind,
                    indent: block.indent,
                    text: block.text,
                    runs: block.runs,
                    links: block.links,
                    footnotes: block.footnotes.clone(),
                    lines,
                    ghost,
                    lead,
                    number: number_of(idx),
                    ime,
                    lh,
                    header: layout.header,
                    folded: matches!(block.kind, BlockKind::CodeFence(_))
                        && layout.lines.is_empty(),
                    fence_info: block.fence_info.clone(),
                    math: layout.math.clone(),
                    diagram: layout.diagram.clone(),
                    table: match (block.table.clone(), layout.table.clone()) {
                        (Some(grid), Some(geo)) => Some(TableRef { grid, geo }),
                        _ => None,
                    },
                });
            }
            // 主光标在前，副光标跟在后面：绘制时第一枚用强调色，其余淡一档
            let mut carets = vec![CaretBox {
                block: v.editor.caret.block,
                byte: v.editor.caret.byte,
            }];
            let mut selection = Vec::new();
            for (a, h) in v.editor.all_ranges() {
                if a.block == h.block && a.byte < h.byte {
                    selection.push(SelBox {
                        block: a.block,
                        range: a.byte..h.byte,
                    });
                }
                if !carets
                    .iter()
                    .any(|c| c.block == h.block && c.byte == h.byte)
                {
                    carets.push(CaretBox {
                        block: h.block,
                        byte: h.byte,
                    });
                }
            }
            let cur = v.search_cur;
            let hits = v
                .search_hits
                .iter()
                .enumerate()
                .map(|(i, (block, start, end))| (*block, *start..*end, i == cur && v.search_open))
                .collect();
            FramePlan {
                blocks: refs,
                carets,
                selection,
                hits,
                images,
                inline_maths,
            }
        });

        let content_x = bounds.left() + plan_content_left(bounds);
        // 文里出现 `[[双链]]` 而项目索引还没建：就地建一次。双链要判断「指得到吗」
        // 才能决定紫/红，不建就只能一律按普通双链画（断链看不出来）。
        {
            let has_wiki = plan.blocks.iter().any(|b| {
                b.links
                    .iter()
                    .any(|l| matches!(l.kind, markdocs_core::model::LinkKind::Wiki))
            });
            if has_wiki && !view.read(cx).palette.ready() {
                if let Some(p) = view.read(cx).path.clone() {
                    view.update(cx, |v, _| v.palette.sync_doc(&p));
                }
            }
        }
        // 图片解码在 prepaint 里做：这里能改 view，缓存也挂在 view 上。
        // 每帧只解 IMAGE_DECODE_PER_FRAME 张，剩下的排到后续帧：
        // 一屏十几张大图时先保证版面出来，再逐帧把图补上。
        view.update(cx, |v, _| v.image_budget = IMAGE_DECODE_PER_FRAME);
        let mut images: Vec<(f32, f32, f32, f32, Option<Arc<RenderImage>>, String)> = Vec::new();
        let mut image_fails: Vec<(Bounds<Pixels>, ShapedLine, String)> = Vec::new();
        // 占位框的窗口坐标（prepaint 里有 bounds，paint 里没有）
        let img_x = bounds.left() + plan_content_left(bounds);
        for (dx, top, w, h, url) in plan.images {
            let data = view.update(cx, |v, _| v.image_for(&url));
            if data.is_none() && crate::net::is_remote(&url) && crate::image::remote_failed(&url) {
                let rect = Bounds::new(
                    point(img_x + px(dx), bounds.top() + px(top)),
                    size(px(w), px(h)),
                );
                let label = i18n::t("image.retry").to_string();
                let run = TextRun {
                    len: label.len(),
                    font: font(family().as_ref()),
                    color: rgb(th().muted).into(),
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let px_size = px(fs() - 3.0);
                let shaped = window.text_system().shape_line(
                    SharedString::from(label),
                    px_size,
                    &[run],
                    None,
                );
                image_fails.push((rect, shaped, url.clone()));
            }
            images.push((dx, top, w, h, data, url));
        }
        // 还有没解完的：清掉待办清单并请求重绘，下一帧继续解一张
        view.update(cx, |v, cx| {
            if !v.image_pending.is_empty() {
                v.image_pending.clear();
                cx.notify();
            }
        });
        let mut lines = Vec::new();
        let mut markers: Vec<(f32, ShapedLine, f32)> = Vec::new();
        let mut bgs: Vec<PaintQuad> = Vec::new();
        let mut caret_quads: Vec<PaintQuad> = Vec::new();
        let mut caret_bounds = None;
        let mut selection_quads = Vec::new();
        let mut hit_quads: Vec<PaintQuad> = Vec::new();
        let mut check_quads: Vec<PaintQuad> = Vec::new();
        let mut check_marks: Vec<(Point<Pixels>, ShapedLine)> = Vec::new();
        let mut task_boxes: Vec<(usize, Bounds<Pixels>)> = Vec::new();
        // 代码块头部：整条 = 折叠/展开，左侧语言标签 = 换语言
        let mut fold_boxes: Vec<(usize, Bounds<Pixels>)> = Vec::new();
        let mut lang_boxes: Vec<(usize, Bounds<Pixels>)> = Vec::new();
        // 表格列边界（块, 左边列号, 矩形）：命中的那条画成强调色
        let mut col_grips: Vec<(usize, usize, Bounds<Pixels>)> = Vec::new();
        let col_hover = view.update(cx, |v, _| v.col_hover);
        let col_dragging = view.update(cx, |v, _| v.col_drag.as_ref().map(|d| (d.block, d.col)));
        let mut cells: Vec<(Pixels, Pixels, ShapedLine, f32)> = Vec::new();
        // Mermaid 图的折线：`paint_path` 只能在 paint 阶段调，这里先把 Path 建好
        let mut paths: Vec<(gpui::Path, gpui::Background)> = Vec::new();

        let base_font = font(family().as_ref());
        let code_font = font("Consolas");
        let layout_metrics = view.update(cx, |v, _| v.editor.layout.metrics().clone());
        let col_right = bounds.right() - plan_content_left(bounds);
        // 提示块的范围：标记行之后的连续引用行都算它的一部分（竖条同色）
        let mut callout_cur: Option<markdocs_core::model::CalloutKind> = None;
        for br in &plan.blocks {
            match br.kind {
                BlockKind::Callout(k) => callout_cur = Some(k),
                BlockKind::Quote => {}
                _ => callout_cur = None,
            }
            let scale = Metrics::scale_for(br.kind);
            let font_px = px(fs() * scale);
            let is_code = matches!(br.kind, BlockKind::CodeFence(_));
            let body_font = if is_code { &code_font } else { &base_font };

            // 代码块：整块底色 + 顶部头部条（语言标签 / 折叠按钮）。
            // 折叠的块 `lines` 为空，只剩头部这一条。
            // 画成 Mermaid 图的块跳过这一整套——它已经不是代码了，
            // 再压一层「mermaid · N 行」只会让人以为渲染失败
            if is_code && br.diagram.is_none() {
                let body_h: f32 = br.lines.iter().map(|l| l.h).sum();
                let box_w = col_right - content_x + px(20.0);
                let left = content_x - px(12.0);
                let top = bounds.top() + px(br.top);
                bgs.push(fill(
                    Bounds::new(point(left, top), size(box_w, px(br.header + body_h))),
                    rgb(th().code_bg),
                ));
                if br.header > 0.0 {
                    bgs.push(fill(
                        Bounds::new(point(left, top), size(box_w, px(br.header))),
                        rgb(th().code_header),
                    ));
                    // 头部和代码之间的分隔线：折叠时也留着，看着才是一条「标签条」
                    bgs.push(fill(
                        Bounds::new(
                            point(left, top + px(br.header) - px(1.0)),
                            size(box_w, px(1.0)),
                        ),
                        rgb(th().status_sep),
                    ));
                }
                // 语言标签（左）：点它换语言。没写语言就显示「纯文本」
                // 源码模式没有头部条（`bare_code`），这一整套标签/角标都不画
                if br.header > 0.0 {
                    let lang_text = fence_label(br);
                    let label_text = if br.folded {
                        let n = br.text.lines().count();
                        format!("{lang_text} · {n} 行")
                    } else {
                        lang_text
                    };
                    let label_px = px((fs() * 0.78).max(11.0));
                    let label_len = label_text.len();
                    let label = window.text_system().shape_line(
                        SharedString::from(label_text),
                        label_px,
                        &[TextRun {
                            len: label_len,
                            font: code_font.clone(),
                            color: rgb(th().muted).into(),
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        }],
                        None,
                    );
                    let label_h = label_px.as_f32() * 1.3;
                    let label_y = br.top + (br.header - label_h) * 0.5;
                    cells.push((
                        bounds.top() + px(label_y),
                        content_x,
                        label.clone(),
                        label_h,
                    ));
                    // 折叠角标（右）：▸ 折着 / ▾ 展开着
                    let chev = if br.folded { "▸" } else { "▾" };
                    let chev_shaped = window.text_system().shape_line(
                        SharedString::from(chev),
                        label_px,
                        &[TextRun {
                            len: chev.len(),
                            font: base_font.clone(),
                            color: rgb(th().muted).into(),
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        }],
                        None,
                    );
                    let chev_x = col_right - px(18.0) - chev_shaped.width();
                    cells.push((bounds.top() + px(label_y), chev_x, chev_shaped, label_h));
                    // 命中区：整条头部 = 折叠/展开，左侧标签那一小片 = 换语言
                    // （`lang_at` 先查，所以点标签不会顺带折叠）
                    let head_rect =
                        Bounds::new(point(left, top), size(box_w, px(br.header.max(1.0))));
                    fold_boxes.push((br.idx, head_rect));
                    lang_boxes.push((
                        br.idx,
                        Bounds::new(
                            point(content_x - px(4.0), top),
                            size(label.width() + px(10.0), px(br.header.max(1.0))),
                        ),
                    ));
                }
            }

            // 表格：二维网格自己画（表头底色 + 网格线 + 每格文本），不参与文本行。
            // 单元格里可能有多行（折行）+ 多个样式段（`**粗**`、`` `码` ``），
            // 所以逐行 shape，一行一条 ShapedLine、多个 TextRun。
            if let Some(t) = &br.table {
                let table_w = t.geo.width;
                let table_h: f32 = t.geo.row_hs.iter().sum();
                // 光标在同一格时，记下它所在那行真正 shape 出来的结果：
                // 字形宽度才是光标该贴的位置，逐字 advance 累加会差出几像素
                let caret_cell = plan
                    .carets
                    .first()
                    .filter(|cb| cb.block == br.idx)
                    .map(|cb| markdocs_core::layout::TableLayout::cell_at(&br.text, cb.byte));
                let mut caret_line: Option<(ShapedLine, usize, f32)> = None;
                // 表头底色
                bgs.push(fill(
                    Bounds::new(
                        point(content_x, bounds.top() + px(br.top)),
                        size(
                            px(table_w),
                            px(t.geo.row_hs.first().copied().unwrap_or(t.geo.row_h)),
                        ),
                    ),
                    rgb(th().table_header_bg),
                ));
                // 横线：每行顶部一条，最后补一条底线
                for r in 0..=t.geo.rows {
                    let y_off = if r == t.geo.rows {
                        table_h
                    } else {
                        t.geo.row_top(r)
                    };
                    let y = bounds.top() + px(br.top + y_off);
                    let color = if r == 0 || r == t.geo.rows {
                        rgb(th().table_line)
                    } else {
                        rgb(th().table_line_soft)
                    };
                    bgs.push(fill(
                        Bounds::new(point(content_x, y), size(px(table_w), px(1.0))),
                        color,
                    ));
                }
                // 竖线：列与列之间。同时登记命中区（±4px、整表高），
                // 鼠标掠过的这条画成强调色，表示可以拖动换列宽
                for (c, x) in t.geo.col_x.iter().enumerate().skip(1) {
                    let hovered =
                        col_hover == Some((br.idx, c - 1)) || col_dragging == Some((br.idx, c - 1));
                    let color = if hovered {
                        rgb(th().accent)
                    } else {
                        rgb(th().table_line_soft)
                    };
                    bgs.push(fill(
                        Bounds::new(
                            point(content_x + px(*x), bounds.top() + px(br.top)),
                            size(px(if hovered { 2.0 } else { 1.0 }), px(table_h)),
                        ),
                        color,
                    ));
                    col_grips.push((
                        br.idx,
                        c - 1,
                        Bounds::new(
                            point(content_x + px(*x) - px(4.0), bounds.top() + px(br.top)),
                            size(px(8.0), px(table_h)),
                        ),
                    ));
                }
                for r in 0..t.geo.rows {
                    for c in 0..t.geo.col_x.len() {
                        let Some(cell) = t.geo.cell(r, c) else {
                            continue;
                        };
                        let align = t.grid.align_of(c);
                        for (li, line) in cell.lines.iter().enumerate() {
                            if line.spans.is_empty() {
                                continue;
                            }
                            let text: String = line.spans.iter().map(|s| s.text.as_str()).collect();
                            if text.is_empty() {
                                continue;
                            }
                            let header = r == 0;
                            let mut runs: Vec<TextRun> = Vec::with_capacity(line.spans.len());
                            for span in &line.spans {
                                let st = span.style;
                                // 代码段换等宽字体，但字号不单独改：`shape_line` 只吃一个
                                // 字号，同一行里混两种字号会被统一成前者
                                let mut f = if st.code {
                                    code_font.clone()
                                } else {
                                    base_font.clone()
                                };
                                // 表头整行加粗（和原来一致），格内 `**` 再叠一层也一样
                                f.weight = if header || st.bold {
                                    FontWeight::BOLD
                                } else {
                                    FontWeight::NORMAL
                                };
                                if st.italic {
                                    f.style = FontStyle::Italic;
                                }
                                if st.code {
                                    f.style = FontStyle::Normal;
                                }
                                let c: gpui::Hsla = rgb(th().text).into();
                                runs.push(TextRun {
                                    len: span.text.len(),
                                    font: f,
                                    color: c,
                                    background_color: if st.code {
                                        Some(rgb(th().inline_code_bg).into())
                                    } else {
                                        None
                                    },
                                    underline: if st.code {
                                        Some(UnderlineStyle {
                                            color: Some(c),
                                            thickness: px(1.0),
                                            wavy: false,
                                        })
                                    } else {
                                        None
                                    },
                                    strikethrough: if st.strike {
                                        Some(StrikethroughStyle {
                                            color: Some(c),
                                            // 1px 在 200% DPI 下几乎看不见，加粗一点
                                            thickness: px(1.6),
                                        })
                                    } else {
                                        None
                                    },
                                });
                            }
                            let shaped = window.text_system().shape_line(
                                SharedString::from(text),
                                font_px,
                                &runs,
                                None,
                            );
                            let x = t.geo.text_x(c, align, line.w);
                            let y =
                                br.top + t.geo.row_top(r) + t.geo.vpad + li as f32 * t.geo.cell_lh;
                            if caret_line.is_none()
                                && matches!(caret_cell, Some((cr, cc, _)) if (cr, cc) == (r, c))
                            {
                                let Some((_, _, off)) = caret_cell else {
                                    unreachable!()
                                };
                                let plain = cell.plain_of(off);
                                let len: usize = line.spans.iter().map(|s| s.text.len()).sum();
                                if plain >= line.start && plain <= line.start + len {
                                    caret_line = Some((shaped.clone(), line.start, line.w));
                                }
                            }
                            cells.push((
                                bounds.top() + px(y),
                                content_x + px(x),
                                shaped,
                                t.geo.cell_lh,
                            ));
                        }
                    }
                }
                // 光标 / 选区落在表格里：按 (行, 列, 格内偏移) 折算成二维坐标，
                // 因为表格不走文本行那套，得单独画。折行之后 y 还要带上行内第几行。
                let in_table = |b: &CaretBox| b.block == br.idx;
                for (ci, cb) in plan.carets.iter().enumerate() {
                    if !in_table(cb) {
                        continue;
                    }
                    let (row, col, off) =
                        markdocs_core::layout::TableLayout::cell_at(&br.text, cb.byte);
                    let (dy, cx) =
                        t.geo
                            .caret_in_cell(row, col, off, &layout_metrics, t.grid.align_of(col));
                    let cx = match (&caret_line, t.geo.cell(row, col)) {
                        (Some((shaped, start, lw)), Some(cell)) => {
                            let plain = cell.plain_of(off);
                            t.geo.text_x(col, t.grid.align_of(col), *lw)
                                + f32::from(shaped.x_for_index(plain.saturating_sub(*start)))
                        }
                        _ => cx,
                    };
                    let cb_bounds = Bounds::new(
                        point(content_x + px(cx) - px(1.0), bounds.top() + px(br.top + dy)),
                        size(px(2.0), px(t.geo.cell_lh)),
                    );
                    let color = if ci == 0 { th().accent } else { th().muted };
                    caret_quads.push(fill(cb_bounds, rgb(color)));
                    if ci == 0 {
                        caret_bounds = Some(cb_bounds);
                    }
                }
                for sel in plan.selection.iter().filter(|s| s.block == br.idx) {
                    let start = sel.range.start.min(br.text.len());
                    let end = sel.range.end.min(br.text.len());
                    let (r0, c0, _) = markdocs_core::layout::TableLayout::cell_at(&br.text, start);
                    let (r1, c1, _) = markdocs_core::layout::TableLayout::cell_at(&br.text, end);
                    // 一格一块底色、逐行铺：跨行拖选时看到的是整行连成的带，
                    // 而不是从起点斜切到终点的一块。
                    for r in r0..=r1.min(t.geo.rows.saturating_sub(1)) {
                        let y = br.top + t.geo.row_top(r);
                        let h = t.geo.row_hs.get(r).copied().unwrap_or(t.geo.row_h);
                        let lo = if r == r0 { c0 } else { 0 };
                        let hi = if r == r1 {
                            c1.min(t.geo.col_w.len().saturating_sub(1))
                        } else {
                            t.geo.col_w.len().saturating_sub(1)
                        };
                        for c in lo..=hi {
                            let x = t.geo.col_x.get(c).copied().unwrap_or(0.0);
                            let w = t.geo.col_w.get(c).copied().unwrap_or(0.0);
                            bgs.push(fill(
                                Bounds::new(
                                    point(content_x + px(x), bounds.top() + px(y)),
                                    size(px(w.max(2.0)), px(h.max(2.0))),
                                ),
                                rgb(th().selection),
                            ));
                        }
                    }
                }
                continue;
            }

            // 行间公式：核心已经把每个字形的位置算好了，这里只负责搬上去。
            // 分数线/根号横线是「没有字形」的绘制项，直接铺矩形。
            if let Some(m) = &br.math {
                let pad = layout_metrics.block_gap;
                let base_y = br.top + pad + m.asc;
                // 公式不缩进也不换行，居中摆放（和 Typora 一致）
                let avail = (col_right - content_x).as_f32();
                let off_x = ((avail - m.w) * 0.5).max(0.0);
                for it in &m.items {
                    match &it.glyph {
                        None => bgs.push(fill(
                            Bounds::new(
                                point(
                                    content_x + px(off_x + it.x),
                                    bounds.top() + px(base_y + it.y),
                                ),
                                size(px(it.w.max(1.0)), px(it.h.max(1.0))),
                            ),
                            rgb(th().text),
                        )),
                        Some(g) => {
                            let mut f = base_font.clone();
                            f.style = if g.italic {
                                FontStyle::Italic
                            } else {
                                FontStyle::Normal
                            };
                            let run = TextRun {
                                len: g.text.len(),
                                font: f.clone(),
                                color: rgb(th().text).into(),
                                background_color: None,
                                underline: None,
                                strikethrough: None,
                            };
                            let shaped = window.text_system().shape_line(
                                SharedString::from(g.text.clone()),
                                px(g.size),
                                &[run],
                                None,
                            );
                            // 字形按基线摆：核心给的是「上沿 + 上沿到基线的距离」，
                            // 而 paint 的基线 = 原点 + (行高 - asc - desc)/2 + asc，
                            // 所以行高取字体真实 asc+desc、原点 = 上沿 + (asc核心 - asc字体)
                            let ts = window.text_system();
                            let fid = ts.resolve_font(&f);
                            let fa = ts.ascent(fid, px(g.size)).as_f32();
                            let fd = ts.descent(fid, px(g.size)).as_f32();
                            cells.push((
                                bounds.top() + px(base_y + it.y + it.asc - fa),
                                content_x + px(off_x + it.x),
                                shaped,
                                fa + fd,
                            ));
                        }
                    }
                }
                continue;
            }

            // Mermaid 图：核心给的是一圈圈折线和一堆字形，
            // 闭合的描边、开放的折线用 paint_path 画，箭头三角也是闭合形
            if let Some(d) = &br.diagram {
                let pad = layout_metrics.block_gap;
                let top = br.top + br.header + pad;
                let off_x = ((col_right - content_x).as_f32() - d.w).max(0.0) * 0.5;
                let base = point(content_x + px(off_x), bounds.top() + px(top));
                for s in &d.shapes {
                    if s.pts.len() < 2 {
                        continue;
                    }
                    let mut b = if s.fill {
                        PathBuilder::fill()
                    } else {
                        PathBuilder::stroke(px(if s.thick { 2.0 } else { 1.2 }))
                    };
                    if s.dashed {
                        b = b.dash_array(&[px(5.0), px(4.0)]);
                    }
                    b.move_to(base + gpui::point(px(s.pts[0].0), px(s.pts[0].1)));
                    for p in &s.pts[1..] {
                        b.line_to(base + gpui::point(px(p.0), px(p.1)));
                    }
                    if s.closed {
                        b.close();
                    }
                    if let Ok(p) = b.build() {
                        paths.push((p, rgb(th().diagram_line).into()));
                    }
                }
                for g in &d.glyphs {
                    let mut f = base_font.clone();
                    f.weight = if g.bold {
                        FontWeight::BOLD
                    } else {
                        FontWeight::NORMAL
                    };
                    let run = TextRun {
                        len: g.text.len(),
                        font: f.clone(),
                        color: rgb(th().text).into(),
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    };
                    let shaped = window.text_system().shape_line(
                        SharedString::from(g.text.clone()),
                        px(g.size),
                        &[run],
                        None,
                    );
                    let ts = window.text_system();
                    let fid = ts.resolve_font(&f);
                    let fa = ts.ascent(fid, px(g.size)).as_f32();
                    let fd = ts.descent(fid, px(g.size)).as_f32();
                    cells.push((
                        bounds.top() + px(top + g.y - fa),
                        content_x + px(off_x + g.x),
                        shaped,
                        fa + fd,
                    ));
                }
                // paint 阶段才画：线的绘制要排在底色之后、文字之前
                continue;
            }

            let disp = build_display(br);
            // 链接区间换算到显示坐标：两端都取 before（不含插在该位置的幽灵标记），
            // 这样 `[` 和 `](url)` 在光标块里显示成灰标记，不会被染成蓝色下划线
            let link_spans: Vec<(usize, usize, u8)> = br
                .links
                .iter()
                .map(|l| {
                    let last = disp.before.len().saturating_sub(1);
                    // 0 普通链接 / 1 双链（指得到）/ 2 双链断链（找不到或重名）
                    let tag = if matches!(l.kind, markdocs_core::model::LinkKind::Wiki) {
                        match view.read(cx).palette.wiki_state(&l.href) {
                            crate::palette::WikiState::Missing
                            | crate::palette::WikiState::Ambiguous => 2,
                            _ => 1,
                        }
                    } else {
                        0
                    };
                    (
                        disp.before[l.start.min(last)],
                        disp.before[l.end.min(last)],
                        tag,
                    )
                })
                .chain(br.footnotes.iter().map(|(s, e, _)| {
                    // 脚注也一样用链接蓝：它是「可以点过去的引用」
                    let last = disp.before.len().saturating_sub(1);
                    (disp.before[(*s).min(last)], disp.before[(*e).min(last)], 0)
                }))
                .collect();
            // 代码块只做一次词法扫描，逐行切出着色区间
            let codelang = match br.kind {
                BlockKind::CodeFence(l) => Some(l),
                _ => None,
            };
            let tokens = if is_code {
                markdocs_core::highlight::code_tokens(codelang.flatten(), &br.text)
            } else {
                Vec::new()
            };
            for (li, lr) in br.lines.iter().enumerate() {
                let dy = lr.dy;
                let line_top = br.top + dy;
                let caret_h = fs() * theme::line_ratio() * scale;

                // 逐片段 shape：每段自带 x 偏移，图片不参与排版（由 prepaint.images 单独画）。
                // 这是 "文字与行内图片同 baseline 混排" 的关键——一行不再是一个字符串。
                let mut shaped_pieces: Vec<(Piece, usize, usize, ShapedLine)> = Vec::new();
                if !br.text.is_empty() {
                    for p in &lr.pieces {
                        if let Piece::Text { start, end, .. } = *p {
                            let end = end.min(br.text.len());
                            if end <= start {
                                continue;
                            }
                            let (d0, d1) = disp.source_span(start, end);
                            if d0 >= d1 {
                                continue;
                            }
                            let slice = &disp.text[d0..d1];
                            // shape_line 遇到 '\n' 会 panic，一行一段的切分必须严谨
                            debug_assert!(
                                !slice.contains('\n'),
                                "shape_line 收到了换行：行切分出错了"
                            );
                            let runs = if is_code {
                                build_code_runs(&tokens, d0..d1, body_font)
                            } else {
                                build_runs(
                                    &disp,
                                    d0..d1,
                                    body_font,
                                    // 已完成的任务项整行灰掉，和勾选框一起表达「做完了」
                                    if matches!(br.kind, BlockKind::Task(true)) {
                                        rgb(th().muted).into()
                                    } else {
                                        // 不用 window.text_style()：那是窗口默认色，深色主题下还是黑的
                                        rgb(th().text).into()
                                    },
                                    font_px,
                                    &link_spans,
                                    // 标题整体加粗，和 Typora 的观感一致
                                    matches!(br.kind, BlockKind::Heading(_)),
                                )
                            };
                            let shaped = window.text_system().shape_line(
                                SharedString::from(slice.to_string()),
                                font_px,
                                &runs,
                                None,
                            );
                            shaped_pieces.push((*p, d0, d1, shaped));
                        }
                    }
                }

                // 选区
                for sel in &plan.selection {
                    if sel.block != br.idx {
                        continue;
                    }
                    for (p, d0, d1, shaped) in &shaped_pieces {
                        if let Piece::Text { start, end, x } = *p {
                            let a = sel.range.start.max(start);
                            let b = sel.range.end.min(end);
                            if b <= a {
                                continue;
                            }
                            let (s, e) = disp.source_span(a, b);
                            let s = s.max(*d0) - d0;
                            let e = e.min(*d1) - d0;
                            if e > s {
                                push_selection_quad(
                                    &mut selection_quads,
                                    shaped,
                                    s,
                                    e,
                                    content_x + px(x),
                                    bounds.top() + px(line_top),
                                    caret_h,
                                    rgb(th().selection),
                                );
                            }
                        }
                    }
                }

                // 查找命中：当前命中用橙色，其余用淡黄
                for (blk, range, is_cur) in &plan.hits {
                    if *blk != br.idx {
                        continue;
                    }
                    for (p, d0, d1, shaped) in &shaped_pieces {
                        if let Piece::Text { start, end, x } = *p {
                            let a = range.start.max(start);
                            let b = range.end.min(end);
                            if b <= a {
                                continue;
                            }
                            let (s, e) = disp.source_span(a, b);
                            let s = s.max(*d0) - d0;
                            let e = e.min(*d1) - d0;
                            if e > s {
                                push_selection_quad(
                                    &mut hit_quads,
                                    shaped,
                                    s,
                                    e,
                                    content_x + px(x),
                                    bounds.top() + px(line_top),
                                    caret_h,
                                    if *is_cur {
                                        rgb(th().hit_cur)
                                    } else {
                                        rgb(th().hit)
                                    },
                                );
                            }
                        }
                    }
                }

                // 光标
                for (ci, c) in plan.carets.iter().enumerate() {
                    if c.block == br.idx && c.byte >= lr.range.start && c.byte <= lr.range.end {
                        let mut cx: Option<f32> = None;
                        for (p, d0, d1, shaped) in &shaped_pieces {
                            if let Piece::Text { start, end, x } = *p {
                                if c.byte >= start && c.byte <= end {
                                    let ci = disp.caret_index(c.byte).clamp(*d0, *d1) - d0;
                                    cx = Some(x + shaped.x_for_index(ci).as_f32());
                                }
                            }
                        }
                        // 光标正好贴在图片上：取图片左沿或右沿
                        if cx.is_none() {
                            for p in &lr.pieces {
                                if let Piece::Image { pos, x, w, .. } = *p {
                                    if c.byte == pos {
                                        cx = Some(x);
                                    } else if c.byte >= pos + 3 {
                                        cx = Some(x + w + markdocs_core::layout::OBJ_HGAP);
                                    }
                                }
                            }
                        }
                        let cx = cx.unwrap_or(0.0);
                        // 组合串已经作为显示串的一段参与排版（`ime` seg），
                        // 这里的光标位置天然就在拼音末尾，不用再手动偏移
                        let b = Bounds::new(
                            point(content_x + px(cx), bounds.top() + px(line_top)),
                            size(px(2.0), px(caret_h)),
                        );
                        let color = if ci == 0 { th().accent } else { th().muted };
                        caret_quads.push(fill(b, rgb(color)));
                        if ci == 0 {
                            caret_bounds = Some(b);
                        }
                    }
                }

                for (p, _d0, _d1, shaped) in shaped_pieces {
                    lines.push((line_top, p.x(), shaped, br.kind));
                }

                if li == 0 && !is_code {
                    // 整块相对版心再右移「嵌套层数 × NEST_STEP」，和正文同一个位移
                    let nest = br.indent as f32 * markdocs_core::layout::NEST_STEP;
                    if let Some(m) = marker_text(br.kind, br.indent) {
                        // 提示块的竖条按类型上色：一眼能分出「注意 / 警告 / 重要」，
                        // 紧跟其后的引用行沿用同一个颜色，拼成一整根
                        let color = match callout_cur {
                            Some(k) => callout_color(k),
                            None => th().muted,
                        };
                        let run = TextRun {
                            len: m.len(),
                            font: base_font.clone(),
                            color: rgb(color).into(),
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        };
                        let sm = window.text_system().shape_line(
                            SharedString::from(m),
                            font_px,
                            &[run],
                            None,
                        );
                        // 多层引用的竖线比一个符号宽，得往左退，否则会压到正文
                        // 多层竖线：左缘固定，每层往右长一条，右端正好停在正文起点左侧
                        let shift = if br.kind == BlockKind::Quote {
                            nest - br.indent as f32 * fs() * 1.03
                        } else {
                            nest
                        };
                        markers.push((line_top, sm, shift));
                    }
                    // 自动标题编号：画在标题左侧的编号栏里，右端给 `# ` 留出位置。
                    // 编号是装饰，正文与光标靠 `Metrics::heading_gutter` 一起右移，
                    // 所以开关它只是重排一次，不会牵连命中与选区。
                    if let Some(num) = &br.number {
                        let cw = fs() * 0.56;
                        let w = cw * num.chars().count() as f32;
                        let run = TextRun {
                            len: num.len(),
                            font: base_font.clone(),
                            color: rgb(th().muted).into(),
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        };
                        let sm = window.text_system().shape_line(
                            SharedString::from(num.clone()),
                            px(fs() * 0.92),
                            &[run],
                            None,
                        );
                        markers.push((line_top, sm, nest - w - cw * 2.0 - 8.0));
                    }
                    // 标题前缀（`# `）：画在正文左侧的空白里，不占正文宽度。
                    // 右端贴着正文起点，所以「光标进出这一段」时正文纹丝不动。
                    if !br.lead.is_empty() {
                        let w = px(fs() * 0.56) * br.lead.chars().count() as f32;
                        let run = TextRun {
                            len: br.lead.len(),
                            font: base_font.clone(),
                            color: rgb(th().ghost).into(),
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        };
                        let sm = window.text_system().shape_line(
                            SharedString::from(br.lead.clone()),
                            px(fs() * 0.92),
                            &[run],
                            None,
                        );
                        markers.push((line_top, sm, nest - w.as_f32() - 2.0));
                    }

                    // 任务列表：勾选框画在列表符号那一列，方形 + 已完成时打勾
                    if let BlockKind::Task(done) = br.kind {
                        let size_px = px(CHECK_SIZE);
                        let left = content_x - px(fs() * 1.6) + px(nest);
                        let top = bounds.top() + px(line_top) + px((br.lh - CHECK_SIZE) * 0.5);
                        let rect = Bounds::new(point(left, top), size(size_px, size_px));
                        check_quads.push(if done {
                            quad(
                                rect,
                                px(3.0),
                                rgb(th().accent),
                                px(1.0),
                                rgb(th().accent),
                                BorderStyle::Solid,
                            )
                        } else {
                            quad(
                                rect,
                                px(3.0),
                                rgb(th().on_accent),
                                px(1.5),
                                rgb(th().check_border),
                                BorderStyle::Solid,
                            )
                        });
                        task_boxes.push((br.idx, rect));
                        if done {
                            let run = TextRun {
                                len: "✓".len(),
                                font: base_font.clone(),
                                color: rgb(th().on_accent).into(),
                                background_color: None,
                                underline: None,
                                strikethrough: None,
                            };
                            let sm = window.text_system().shape_line(
                                SharedString::from("✓"),
                                px(CHECK_SIZE - 1.0),
                                &[run],
                                None,
                            );
                            check_marks.push((point(left + px(1.5), top + px(0.5)), sm));
                        }
                    }
                }
            }
        }

        // 勾选框的命中区域交给视图层：鼠标按下时按窗口坐标直接比对，
        // 不用再从坐标反推「这是第几块的方框」
        // 段落左侧入口：鼠标停在哪段，那段左边就露出抓手与上下「+」。
        // 源码模式没有块的概念，整段关掉。
        let mut gutter: Vec<(Bounds<Pixels>, ShapedLine)> = Vec::new();
        let mut gutter_hits: Vec<(usize, u8, Bounds<Pixels>)> = Vec::new();
        {
            let hover_block = view.update(cx, |v, _| v.hover_block);
            let source_mode = view.read(cx).editor.source_mode;
            if let Some(hb) = hover_block.filter(|_| !source_mode) {
                if let Some(br) = plan.blocks.iter().find(|b| b.idx == hb) {
                    let top = bounds.top() + px(br.top);
                    let gfont_px = px(fs() - 2.0);
                    let mut add = |label: &str, rect: Bounds<Pixels>, kind: u8| {
                        let run = TextRun {
                            len: label.len(),
                            font: base_font.clone(),
                            color: rgb(th().muted).into(),
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        };
                        let shaped = window.text_system().shape_line(
                            SharedString::from(label.to_string()),
                            gfont_px,
                            &[run],
                            None,
                        );
                        gutter.push((rect, shaped));
                        gutter_hits.push((br.idx, kind, rect));
                    };
                    let gs = px(GUTTER_SIZE);
                    // 抓手在块首行左侧；「+」贴着块顶与块底，点它就地插一个空段落
                    let grab_x = content_x - px(GUTTER_SIZE + 30.0);
                    if grab_x > bounds.left() {
                        let y = top + px((br.lh - GUTTER_SIZE) * 0.5);
                        add("≡", Bounds::new(point(grab_x, y), size(gs, gs)), 2);
                    }
                    let plus_x = content_x - px(GUTTER_SIZE + 10.0);
                    add(
                        "+",
                        Bounds::new(point(plus_x, top - px(2.0)), size(gs, gs)),
                        0,
                    );
                    let y = top + px((br.height - GUTTER_SIZE + 2.0).max(0.0));
                    add("+", Bounds::new(point(plus_x, y), size(gs, gs)), 1);
                }
            }
        }

        let more = view.update(cx, |v, cx| {
            v.task_boxes = task_boxes;
            v.fold_boxes = fold_boxes;
            v.lang_boxes = lang_boxes;
            v.col_grips = col_grips;
            v.gutter_boxes = gutter_hits;
            // 远程图占位框：点击 = 清掉失败记录重新抓
            v.image_fail_boxes = image_fails
                .iter()
                .map(|(b, _, u)| (*b, u.clone()))
                .collect();
            // 大文档打开时只排了首屏，剩下的在这里按帧预算补；
            // 还没排完就再要一帧（排完这一行就再也不进来了）
            let more = v.editor.warm(markdocs_core::editor::WARM_BUDGET_US);
            if more {
                cx.notify();
            }
            more
        });
        let _ = more;

        PrepaintState {
            lines,
            markers,
            bgs,
            carets: caret_quads,
            selection: selection_quads,
            hits: hit_quads,
            checks: check_quads,
            paths,
            cells,
            check_marks,
            inline_maths: plan
                .inline_maths
                .into_iter()
                .map(|(x, top, w, h, src)| (content_x + px(x), bounds.top() + px(top), w, h, src))
                .collect(),
            caret_bounds,
            images,
            image_fails,
            gutter,
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _rl: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus_handle = self.view.read(cx).focus_handle.clone();
        window.handle_input(
            &focus_handle,
            ElementInputHandler::new(bounds, self.view.clone()),
            cx,
        );

        for q in prepaint.bgs.drain(..) {
            window.paint_quad(q);
        }

        // 图的线和箭头压在所有底色之上、文字之下
        for (path, color) in prepaint.paths.drain(..) {
            window.paint_path(path, color);
        }

        // 行内公式：和自己的行间公式共用一套「核心给位置、这里只搬上去」的画法
        for (left, top, _w, _h, src) in prepaint.inline_maths.drain(..) {
            let expr = markdocs_core::math::parse(&src);
            let metrics = self.view.read(cx).editor.layout.metrics().clone();
            let mb = markdocs_core::math::layout(&expr, &metrics, fs());
            let base_y = top + px(mb.asc);
            let mut mfont = font(family().as_ref());
            for it in &mb.items {
                match &it.glyph {
                    None => window.paint_quad(fill(
                        Bounds::new(
                            point(left + px(it.x), base_y + px(it.y)),
                            size(px(it.w.max(1.0)), px(it.h.max(1.0))),
                        ),
                        rgb(th().text),
                    )),
                    Some(g) => {
                        mfont.style = if g.italic {
                            FontStyle::Italic
                        } else {
                            FontStyle::Normal
                        };
                        let run = TextRun {
                            len: g.text.len(),
                            font: mfont.clone(),
                            color: rgb(th().text).into(),
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        };
                        let shaped = window.text_system().shape_line(
                            SharedString::from(g.text.clone()),
                            px(g.size),
                            &[run],
                            None,
                        );
                        let ts = window.text_system();
                        let fid = ts.resolve_font(&mfont);
                        let fa = ts.ascent(fid, px(g.size)).as_f32();
                        let fd = ts.descent(fid, px(g.size)).as_f32();
                        // 行盒顶 = 基线 - 字体 ascent，行盒高 = asc + desc：
                        // 这样 paint 时基线正好回到 `base_y + it.y + it.asc`
                        let _ = shaped.paint(
                            point(left + px(it.x), base_y + px(it.y + it.asc - fa)),
                            px(fa + fd),
                            TextAlign::Left,
                            None,
                            window,
                            cx,
                        );
                    }
                }
            }
        }

        for (top, left, line, h) in prepaint.cells.drain(..) {
            let _ = line.paint(point(left, top), px(h), TextAlign::Left, None, window, cx);
        }

        for q in prepaint.checks.drain(..) {
            window.paint_quad(q);
        }
        let check_marks = std::mem::take(&mut prepaint.check_marks);
        for (at, line) in check_marks {
            let _ = line.paint(at, px(CHECK_SIZE - 1.0), TextAlign::Left, None, window, cx);
        }

        // 段落左侧的抓手与「+」：淡底圆角方框，文字居中
        for (rect, line) in prepaint.gutter.drain(..) {
            window.paint_quad(quad(
                rect,
                px(4.0),
                rgb(th().code_bg),
                px(1.0),
                rgb(th().muted),
                BorderStyle::Solid,
            ));
            let lw = line.width();
            let _ = line.paint(
                point(
                    rect.left() + (rect.size.width - lw) / 2.0,
                    rect.top() + px(0.5),
                ),
                px(fs() - 2.0),
                TextAlign::Left,
                None,
                window,
                cx,
            );
        }

        for q in prepaint.hits.drain(..) {
            window.paint_quad(q);
        }

        for q in prepaint.selection.drain(..) {
            window.paint_quad(q);
        }

        let content_x = bounds.left() + plan_content_left(bounds);

        // 图片：块级图片与行内图片共用这条路径，区别只在 left/top 由排版给出
        for (dx, top, w, h, data, url) in prepaint.images.drain(..) {
            let rect = Bounds::new(
                point(content_x + px(dx), bounds.top() + px(top)),
                size(px(w), px(h)),
            );
            match data {
                Some(img) => {
                    // 预留框是 16:9（远程图没解码前不知道真实比例），
                    // 图到了按真实比例居中塞进去，绝不拉伸
                    let (cw, ch) = crate::image::cached_size(&url).unwrap_or((w as u32, h as u32));
                    let (cw, ch) = (cw as f32, ch as f32);
                    let s = if cw > 0.0 && ch > 0.0 {
                        (w / cw).min(h / ch)
                    } else {
                        1.0
                    };
                    let (dw, dh) = (cw * s, ch * s);
                    let fitted = Bounds::new(
                        point(
                            rect.left() + px((w - dw) / 2.0),
                            rect.top() + px((h - dh) / 2.0),
                        ),
                        size(px(dw), px(dh)),
                    );
                    let _ =
                        window.paint_image(fitted, fitted, gpui::Corners::default(), img, 0, false);
                }
                // 加载失败也要占位，否则整块空白看起来像排版错乱
                None => window.paint_quad(fill(rect, rgb(th().code_bg))),
            }
        }
        // 远程图失败：上下两条细边 + 居中的「点击重试」，点一下重新抓
        for (rect, line, _url) in prepaint.image_fails.drain(..) {
            let t = px(1.0);
            let top_edge = Bounds::new(rect.origin, size(rect.size.width, t));
            let bottom_edge = Bounds::new(
                point(rect.origin.x, rect.origin.y + rect.size.height - t),
                size(rect.size.width, t),
            );
            window.paint_quad(fill(top_edge, rgb(th().muted)));
            window.paint_quad(fill(bottom_edge, rgb(th().muted)));
            let lw = line.width();
            // 垂直居中：按行高估（不带基线度量，免得依赖具体 shaping 实现）
            let lh = px((fs() - 3.0) * 1.4);
            let ly = rect.origin.y + (rect.size.height - lh) / 2.0;
            let _ = line.paint(
                point(rect.origin.x + (rect.size.width - lw) / 2.0, ly),
                px(fs() - 3.0),
                gpui::TextAlign::Left,
                None,
                window,
                cx,
            );
        }

        for (top, x, line, kind) in prepaint.lines.drain(..) {
            let lh = px(fs() * theme::line_ratio() * Metrics::scale_for(kind));

            let _ = line.paint(
                point(content_x + px(x), bounds.top() + px(top)),
                lh,
                TextAlign::Left,
                None,
                window,
                cx,
            );
        }

        for (top, marker, nest) in prepaint.markers.drain(..) {
            let lh = px(fs() * theme::line_ratio());
            let _ = marker.paint(
                point(
                    content_x - px(fs() * 1.5) + px(nest),
                    bounds.top() + px(top),
                ),
                lh,
                TextAlign::Left,
                None,
                window,
                cx,
            );
        }

        // 专注模式：光标所在段之外盖一层页面底色，把其余行压淡（对齐 Typora 的淡化）。
        // 盖的是整行宽度的两块矩形（上方 / 下方），不用逐块改文字颜色，
        // 打字时布局一变也不会留下没刷新的旧色。
        if crate::persist::focus_mode() {
            let (top, h) = {
                let v = self.view.read(cx);
                let idx = v.editor.caret.block;
                (
                    v.editor.layout.y_of(idx) as f32 - v.editor.scroll as f32,
                    v.editor.layout.height_of(idx) as f32,
                )
            };
            let mut scrim: gpui::Hsla = rgb(th().page).into();
            scrim.a = 0.84;
            let focus_top = bounds.top() + px(top);
            let focus_bottom = focus_top + px(h);
            if focus_top > bounds.top() {
                window.paint_quad(fill(
                    Bounds::new(
                        bounds.origin,
                        size(bounds.size.width, focus_top - bounds.top()),
                    ),
                    scrim,
                ));
            }
            let tail = bounds.bottom() - focus_bottom;
            if tail > px(0.0) {
                window.paint_quad(fill(
                    Bounds::new(
                        point(bounds.left(), focus_bottom),
                        size(bounds.size.width, tail),
                    ),
                    scrim,
                ));
            }
        }

        for q in prepaint.carets.drain(..) {
            window.paint_quad(q);
        }

        self.view.update(cx, |v, _| {
            v.last_caret = prepaint.caret_bounds.take();
        });
    }
}

/// 正文左沿：窗口里横向居中，留够两侧边距。
pub(crate) fn plan_content_left(bounds: Bounds<Pixels>) -> Pixels {
    let w = bounds.size.width.as_f32();
    let avail = (w - 2.0 * MARGIN).clamp(280.0, CONTENT_WIDTH);
    px(((w - avail) / 2.0).max(24.0))
}

fn build_runs(
    disp: &BlockDisplay,
    range: Range<usize>,
    base_font: &gpui::Font,
    color: gpui::Hsla,
    font_px: Pixels,
    // 链接的显示区间（已由源区间换算过）；第三项 0 普通链接 / 1 双链 / 2 双链断链
    links: &[(usize, usize, u8)],
    // 标题块：整块按粗体排，行内 `**` 只是让它还是粗体
    heading: bool,
) -> Vec<TextRun> {
    let _ = font_px;
    let mut runs: Vec<TextRun> = Vec::new();
    for seg in &disp.segs {
        let s = seg.start.max(range.start);
        let e = seg.end.min(range.end);
        if e <= s {
            continue;
        }
        let mut f = base_font.clone();
        f.weight = if seg.style.bold || heading {
            FontWeight::BOLD
        } else {
            FontWeight::NORMAL
        };
        f.style = if seg.style.italic {
            FontStyle::Italic
        } else {
            FontStyle::Normal
        };
        // 幽灵标记用灰字，和正文区分开；组合串用强调色 + 下划线表示「还没上屏」
        let c: gpui::Hsla = if seg.ime {
            rgb(th().accent).into()
        } else if seg.ghost {
            rgb(th().ghost).into()
        } else {
            color
        };
        // 一个样式段可能横跨链接边界，按链接再切一刀
        let mut p = s;
        while p < e {
            let link = if seg.ghost {
                None
            } else {
                links.iter().find(|(a, b, _)| p >= *a && p < *b).copied()
            };
            // 没有落在链接里时，也要在「下一个链接起点」处切一刀：
            // 否则整段普通文字会被一次性吃掉，段里的链接永远轮不到被染色
            let next_start = links
                .iter()
                .filter(|(a, _, _)| *a > p)
                .map(|(a, _, _)| *a)
                .min()
                .unwrap_or(e)
                .min(e);
            let end = link
                .map(|(_, b, _)| b.min(e))
                .unwrap_or(next_start)
                .max(p + 1)
                .min(e);
            let lc: gpui::Hsla = match link.map(|(_, _, t)| t) {
                // 双链用强调紫，和外部 URL 的蓝区分开；断链标红，一眼看出要修
                Some(1) => rgb(th().wiki_link).into(),
                Some(2) => rgb(th().danger).into(),
                Some(_) => rgb(th().accent).into(),
                None => c,
            };
            runs.push(TextRun {
                len: end - p,
                font: f.clone(),
                color: lc,
                background_color: if seg.style.code && !seg.ghost {
                    Some(rgb(th().inline_code_bg).into())
                } else {
                    None
                },
                underline: if seg.style.code || link.is_some() || seg.ime {
                    Some(UnderlineStyle {
                        color: Some(lc),
                        thickness: px(1.0),
                        wavy: false,
                    })
                } else {
                    None
                },
                strikethrough: if seg.style.strike {
                    Some(StrikethroughStyle {
                        color: Some(lc),
                        thickness: px(1.6),
                    })
                } else {
                    None
                },
            });
            p = end;
        }
    }
    runs
}

/// 代码块的词法着色：按 token 区间切成多段 TextRun，未覆盖处用普通代码色。
fn code_color(t: markdocs_core::CodeToken) -> gpui::Hsla {
    use markdocs_core::CodeToken::*;
    match t {
        Keyword => rgb(th().tok_kw).into(),
        Str => rgb(th().tok_str).into(),
        Comment => rgb(th().tok_comment).into(),
        Number => rgb(th().tok_number).into(),
        Type => rgb(th().tok_type).into(),
    }
}

fn build_code_runs(
    tokens: &[(usize, usize, markdocs_core::CodeToken)],
    range: Range<usize>,
    base_font: &gpui::Font,
) -> Vec<TextRun> {
    let default_color: gpui::Hsla = rgb(th().code_text).into();
    let mut runs: Vec<TextRun> = Vec::new();
    let push = |runs: &mut Vec<TextRun>, a: usize, b: usize, color: gpui::Hsla| {
        if b <= a {
            return;
        }
        runs.push(TextRun {
            len: b - a,
            font: base_font.clone(),
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        });
    };
    let mut cur = range.start;
    for (s, e, t) in tokens {
        let (s, e) = ((*s).max(range.start), (*e).min(range.end));
        if e <= s {
            continue;
        }
        if s > cur {
            push(&mut runs, cur, s, default_color);
        }
        push(&mut runs, s.max(cur), e, code_color(*t));
        cur = cur.max(e);
    }
    if cur < range.end {
        push(&mut runs, cur, range.end, default_color);
    }
    runs
}

fn push_selection_quad(
    out: &mut Vec<PaintQuad>,
    shaped: &ShapedLine,
    s: usize,
    e: usize,
    content_x: Pixels,
    top: Pixels,
    lh: f32,
    color: gpui::Rgba,
) {
    let x0 = shaped.x_for_index(s);
    let x1 = shaped.x_for_index(e);
    out.push(fill(
        Bounds::new(point(content_x + x0, top), size(x1 - x0, px(lh))),
        color,
    ));
}

impl BlockRef {
    fn style_at(&self, byte: usize) -> MdStyle {
        let mut acc = 0usize;
        for r in &self.runs {
            if byte < acc + r.len {
                return r.style;
            }
            acc += r.len;
        }
        MdStyle::PLAIN
    }
}

/// 一块文本的「显示串」：正文 + 光标处插进来的语法标记。
///
/// 排版、光标、选区全部在这个显示坐标系里算，最后再由 `map` 换回源字节。
struct BlockDisplay {
    text: String,
    segs: Vec<Seg>,
    /// 源字节位置 → 该位置「之前」的显示偏移（不含插在这里的幽灵标记）
    before: Vec<usize>,
    /// 源字节位置 → 该位置「之后」的显示偏移（含幽灵标记）
    after: Vec<usize>,
}

struct Seg {
    start: usize,
    end: usize,
    style: MdStyle,
    ghost: bool,
    /// 输入法组合串：画正文色 + 强调色下划线（「还没上屏」的视觉约定）
    ime: bool,
}

impl BlockDisplay {
    /// 一段源区间对应的显示区间：起点不含幽灵标记，终点含
    fn source_span(&self, a: usize, b: usize) -> (usize, usize) {
        let last = self.before.len().saturating_sub(1);
        (self.before[a.min(last)], self.after[b.min(last)])
    }

    /// 光标位置：插在该位置的标记要落在光标左边
    fn caret_index(&self, byte: usize) -> usize {
        let last = self.after.len().saturating_sub(1);
        self.after[byte.min(last)]
    }
}

fn push_seg(segs: &mut Vec<Seg>, start: usize, end: usize, style: MdStyle, ghost: bool) {
    if let Some(last) = segs.last_mut() {
        if last.end == start && last.style == style && last.ghost == ghost && !last.ime {
            last.end = end;
            return;
        }
    }
    segs.push(Seg {
        start,
        end,
        style,
        ghost,
        ime: false,
    });
}

fn build_display(br: &BlockRef) -> BlockDisplay {
    let mut out = String::new();
    let mut segs: Vec<Seg> = Vec::new();
    let n = br.text.len();
    let mut before = vec![0usize; n + 1];
    let mut after = vec![0usize; n + 1];
    let mut gi = 0usize;
    let mut ime_done = false;
    let mut off = 0usize;
    loop {
        before[off] = out.len();
        while gi < br.ghost.len() && br.ghost[gi].0 <= off {
            let start = out.len();
            out.push_str(&br.ghost[gi].1);
            let end = out.len();
            push_seg(&mut segs, start, end, MdStyle::PLAIN, true);
            gi += 1;
        }
        // 组合串紧跟在幽灵标记后面（`**粗体**|拼音` 这种顺序才和光标对得上）
        if let Some((at, s)) = &br.ime {
            if !ime_done && *at <= off {
                let start = out.len();
                out.push_str(s);
                segs.push(Seg {
                    start,
                    end: out.len(),
                    style: MdStyle::PLAIN,
                    ghost: false,
                    ime: true,
                });
                ime_done = true;
            }
        }
        after[off] = out.len();
        if off >= n {
            break;
        }
        let ch = br.text[off..].chars().next().unwrap();
        let style = br.style_at(off);
        let start = out.len();
        out.push(ch);
        let len = ch.len_utf8();
        push_seg(&mut segs, start, out.len(), style, false);
        for k in off + 1..=off + len {
            if k <= n {
                before[k] = out.len();
                after[k] = out.len();
            }
        }
        off += len;
    }
    BlockDisplay {
        text: out,
        segs,
        before,
        after,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn task_box_hit_test_picks_the_right_block() {
        let boxes = vec![
            (
                3,
                Bounds::new(point(px(40.0), px(100.0)), size(px(13.0), px(13.0))),
            ),
            (
                7,
                Bounds::new(point(px(40.0), px(140.0)), size(px(13.0), px(13.0))),
            ),
        ];
        assert_eq!(task_box_at(&boxes, point(px(45.0), px(105.0))), Some(3));
        assert_eq!(task_box_at(&boxes, point(px(45.0), px(145.0))), Some(7));
        assert_eq!(
            task_box_at(&boxes, point(px(60.0), px(105.0))),
            None,
            "方框右边不算点中"
        );
    }

    /// 回归：链接落在普通样式段中间时，必须被切出一道独立的 run。
    ///
    /// 之前 `build_runs` 只在「当前位置就是链接起点」时才切，普通段落一口气
    /// 整段吞掉，链接永远不会染色——界面上表现为链接全是黑字，而且不报错。
    #[test]
    fn link_inside_plain_segment_gets_its_own_run() {
        let text = "看文档吧";
        let br = BlockRef {
            idx: 0,
            top: 0.0,
            height: 30.0,
            kind: BlockKind::Paragraph,
            indent: 0,
            text: text.to_string(),
            runs: vec![markdocs_core::model::Run {
                len: text.len(),
                style: markdocs_core::model::Style::PLAIN,
            }],
            links: vec![markdocs_core::model::InlineLink {
                start: 3,
                end: 9,
                href: "https://x.dev".into(),
                kind: markdocs_core::model::LinkKind::Inline,
            }],
            footnotes: Vec::new(),
            lines: Vec::new(),
            ghost: Vec::new(),
            lead: String::new(),
            number: None,
            ime: None,
            lh: 29.75,
            header: 0.0,
            folded: false,
            fence_info: None,
            math: None,
            diagram: None,
            table: None,
        };
        let disp = build_display(&br);
        let spans: Vec<(usize, usize, u8)> = br
            .links
            .iter()
            .map(|l| {
                let last = disp.before.len().saturating_sub(1);
                (
                    disp.before[l.start.min(last)],
                    disp.before[l.end.min(last)],
                    0,
                )
            })
            .collect();
        let font = font(family().as_ref());
        let runs = build_runs(
            &disp,
            0..disp.text.len(),
            &font,
            rgb(th().text).into(),
            px(17.0),
            &spans,
            false,
        );
        // 把 run 摊平回字符区间，找出被染成链接蓝的那几段
        let mut acc = 0usize;
        let mut linked = Vec::new();
        for r in &runs {
            if r.color == rgb(th().accent).into() {
                linked.push(acc..acc + r.len);
            }
            acc += r.len;
        }
        assert_eq!(linked, vec![3..9], "链接区间要自成一段");
        assert_eq!(acc, disp.text.len(), "run 长度必须铺满整行");
    }

    /// 输入法组合串要真的进显示串（才能占宽度、把后文推开），
    /// 而且排在幽灵标记之后、光标之前。
    #[test]
    fn ime_text_joins_the_display_string() {
        let text = "ab";
        let br = BlockRef {
            idx: 0,
            top: 0.0,
            height: 30.0,
            kind: BlockKind::Paragraph,
            indent: 0,
            text: text.to_string(),
            runs: vec![markdocs_core::model::Run {
                len: text.len(),
                style: markdocs_core::model::Style::PLAIN,
            }],
            links: Vec::new(),
            footnotes: Vec::new(),
            lines: Vec::new(),
            ghost: vec![(1, "**".to_string())],
            lead: String::new(),
            number: None,
            ime: Some((1, "zh".to_string())),
            lh: 29.75,
            header: 0.0,
            folded: false,
            fence_info: None,
            math: None,
            diagram: None,
            table: None,
        };
        let disp = build_display(&br);
        assert_eq!(disp.text, "a**zhb", "顺序应是 标记 → 拼音 → 后文");
        assert_eq!(disp.caret_index(1), 5, "光标要落在拼音末尾，不是标记后面");
        let seg = disp.segs.iter().find(|s| s.ime).expect("组合串要自成一段");
        assert_eq!(&disp.text[seg.start..seg.end], "zh");
        assert!(!seg.ghost, "组合串不是幽灵标记：它要用正文色 + 下划线");

        // 再渲染一遍 run：组合串那段必须带下划线且是强调色
        let font = font(family().as_ref());
        let runs = build_runs(
            &disp,
            0..disp.text.len(),
            &font,
            rgb(th().text).into(),
            px(17.0),
            &[],
            false,
        );
        let ime_run = runs
            .iter()
            .find(|r| r.underline.is_some() && !r.font.weight.eq(&FontWeight::BOLD))
            .expect("组合串要有下划线");
        assert_eq!(ime_run.len, 2);
        assert_eq!(ime_run.color, rgb(th().accent).into());
    }
}
