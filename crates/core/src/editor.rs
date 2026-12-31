//! 编辑会话：光标、选区、输入法、撤销栈，以及与布局缓存的联动。
//!
//! 一条铁律：**任何改动只触碰受影响的那几个块**，并立刻把这些块标脏、
//! 让 [`LayoutCache`] 重排它们。不做全文重排 —— 这是延迟能不能压到亚毫秒的分水岭。

use crate::inline;
use crate::layout::{LayoutCache, Metrics};
use crate::model::{Block, BlockKind, Document, Style};
use crate::offsets;
use std::cmp::Reverse;

/// 表格的行列动作，光标所在格就是落点。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableOp {
    RowAbove,
    RowBelow,
    DeleteRow,
    ColLeft,
    ColRight,
    DeleteCol,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Caret {
    pub block: usize,
    pub byte: usize,
}

/// 块数超过这个量级才改走「首屏 + 后台补齐」的懒排版。
/// 日常文档（几百到一两千块）全量排也就一两毫秒，没必要为了省这点钱牺牲
/// 「打开即可精确跳转」——高度表一开始就是真的，滚动条、大纲、脚注跳转都不抖。
pub const LAZY_LAYOUT_BLOCKS: usize = 2000;

/// 每帧给补排留的时间预算（微秒）。1 ms 大约能排 1500~2000 块，
/// 四万多块的文档十几帧就补齐，界面全程不会卡在某一帧。
pub const WARM_BUDGET_US: u64 = 1000;

#[derive(Clone, Debug)]
#[allow(clippy::large_enum_variant)] // Text 变体带着整段原文，装箱会把每次 undo 变成一次堆分配
pub enum Undo {
    Text {
        idx: usize,
        before: Block,
        caret: Caret,
    },
    Structure {
        start: usize,
        before: Vec<Block>,
        /// 这一步在 `start` 处「留下了几个块」。撤销时用它把整段换回 `before`，
        /// 块数变化（回车多出一个、退格少掉一个、粘贴多出好几个）才不会残留。
        count: usize,
        caret: Caret,
    },
}

/// 查找/替换的三个开关
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FindOpts {
    pub case_sensitive: bool,
    /// 整个词才命中：前后紧邻的字符不是字母、数字或下划线
    pub whole_word: bool,
    pub regex: bool,
}

/// 查找不进的块：这几个块的 `text` 不是正文（图片是 URL、分隔线是符号、
/// 定义行是记账用），搜进去只会让人莫名其妙。
fn search_skips(kind: BlockKind) -> bool {
    matches!(
        kind,
        BlockKind::Image | BlockKind::ThematicBreak | BlockKind::LinkDef | BlockKind::FootnoteDef
    )
}

fn compile_regex(query: &str, opts: FindOpts) -> Result<Option<regex::Regex>, regex::Error> {
    if !opts.regex {
        return Ok(None);
    }
    let r = regex::RegexBuilder::new(query)
        .case_insensitive(!opts.case_sensitive)
        .build()?;
    Ok(Some(r))
}

fn whole_word_at(text: &str, start: usize, end: usize) -> bool {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let before = text[..start].chars().next_back();
    let after = text[end..].chars().next();
    !before.is_some_and(word) && !after.is_some_and(word)
}

pub struct Editor {
    pub doc: Document,
    pub caret: Caret,
    pub anchor: Option<Caret>,
    pub layout: LayoutCache,
    /// 输入法组合中的字符串（未上屏）
    pub composition: Option<String>,
    pub undo_stack: Vec<Undo>,
    pub redo_stack: Vec<Undo>,
    pub scroll: f64,
    pub viewport_height: f64,
    /// 每次文档内容变化就 +1。视图层拿它和「上次保存时的 revision」比对，
    /// 判定有无未保存改动 —— 比每次按键都序列化全文比对要便宜几个数量级。
    pub revision: u64,
    /// 上下移动的目标列（行内 x）。只在连续上下穿行时沿用，别的操作会清掉。
    pub goal_x: Option<f32>,
    /// 上一次文本编辑落点（块, 边界字节, 时间）。用来把「连打一串字」合成一步撤销。
    pub last_edit: Option<(usize, usize, std::time::Instant)>,
    /// 上一次渲染时光标停在哪一块。settle_active 拿它判「换块了没有」。
    pub active_seen: Option<usize>,
    /// settled 到哪一版内容了（同一版只试一次，别每帧都重解析）。
    pub settle_tried: u64,
    /// 整篇源码模式：文档被装成「一个不含语言名的围栏块」，
    /// 保存/草稿导出的都是块里的原始文本，而不是重新序列化的 markdown。
    pub source_mode: bool,
    /// 只读：改内容的入口一律拒掉。放在模型层而不是视图层，
    /// 是为了不漏——视图层有二十多个编辑入口，模型层只有这一道闸。
    /// 光标移动、选择、复制、查找、折叠不受影响。
    pub read_only: bool,
    /// 副光标 / 副选区：同一次能改多处（Ctrl+点击加光标、Ctrl+D 逐个选中同词）。
    /// 每项 `(anchor, caret)`，主选区仍由 `caret` + `anchor` 表示。
    pub extra: Vec<(Caret, Caret)>,
    /// 折叠起来的标题（按 `Block.id`）：它到下一个同级或更高级标题之间的块在版面上藏起来。
    /// 用 id 不用下标，编辑挪动下标时折叠仍落在原来那一节上。
    pub folded_sections: Vec<u64>,
}

impl Editor {
    pub fn new(doc: Document, metrics: Metrics) -> Self {
        let mut e = Editor {
            doc,
            caret: Caret::default(),
            anchor: None,
            layout: LayoutCache::new(metrics),
            composition: None,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            scroll: 0.0,
            viewport_height: 900.0,
            revision: 0,
            goal_x: None,
            last_edit: None,
            active_seen: None,
            settle_tried: 0,
            source_mode: false,
            read_only: false,
            extra: Vec::new(),
            folded_sections: Vec::new(),
        };
        let n = e.doc.blocks.len();
        e.layout.sync_len(n);
        // 小文档（日常写作那种）直接全量排：高度表一开始就是真的，跳转、滚动条、
        // 大纲定位全都不用等。大文档先只排首屏——46 万字的文档全排一次 30 ms 上下，
        // 用户点开文件要等这一下；剩下的交给视图层每帧 `warm` 补，几帧就齐了。
        if n <= LAZY_LAYOUT_BLOCKS {
            let Editor { layout, doc, .. } = &mut e;
            for (i, b) in doc.blocks.iter().enumerate() {
                layout.relayout(i, b);
            }
        } else {
            let viewport = e.viewport_height;
            let Editor { layout, doc, .. } = &mut e;
            layout.invalidate_all(n);
            // 首屏 + 上下各一屏：滚动一点点也不会立刻撞到未排区域
            layout.warm_until(&doc.blocks, viewport * 3.0);
        }
        e
    }

    pub fn from_markdown(src: &str) -> Self {
        let mut doc = Document::default();
        for (kind, inl, raw) in inline::parse_document(src) {
            let id = doc.alloc_id();
            let mut b = Block::new(id, kind, inl.text);
            b.runs = inl.runs;
            b.images = inl.images;
            b.inline_math = inl.maths;
            b.links = inl.links;
            // 脚注表也必须在：漏了它，正文里的上标就成了没有来源的孤立字符，
            // 导出的 HTML 也就没有 `#fn-x` 可指（视图层自己另拷了一份，所以界面看不出来）
            b.footnotes = inl.footnotes;
            b.table = inl.table;
            b.image_alt = inl.image_alt;
            // 围栏的语言名单独记一份：`Lang` 只有 5 档，`json`/`sql` 都会落到 Other
            b.fence_info = if matches!(kind, BlockKind::CodeFence(_)) {
                crate::model::fence_info_of_raw(&raw)
            } else {
                None
            };
            b.source = Some(raw.clone());
            // 引用的层级来自 `> > `，其他块的层级来自行首空格
            b.indent = if matches!(b.kind, BlockKind::Quote | BlockKind::Callout(_)) {
                inline::quote_depth(&raw).saturating_sub(1)
            } else {
                inline::indent_level(&raw)
            };
            doc.blocks.push(b);
        }
        if doc.blocks.is_empty() {
            doc.push(BlockKind::Paragraph, "");
        }
        Self::new(doc, Metrics::default())
    }

    /// 从文件打开：命中解析缓存就跳过 `parse_document`，直接复用块树。
    ///
    /// 缓存只认「路径 + 大小 + mtime」，所以保存之后再打开一定重解析；
    /// 块 id 是按最大 id 往后接的，不会和新建的块撞号。
    pub fn from_file(src: &str, path: &std::path::Path) -> Self {
        let key = crate::cache::FileKey::of(path);
        if let Some(key) = key.clone() {
            let cached = crate::cache::global().lock().unwrap().get(&key);
            if let Some(blocks) = cached {
                return Self::new(Document::from_blocks(blocks), Metrics::default());
            }
        }
        let editor = Self::from_markdown(src);
        if let Some(key) = key {
            let blocks = editor.doc.blocks.clone();
            crate::cache::global().lock().unwrap().put(key, blocks);
        }
        editor
    }

    pub fn markdown(&self) -> String {
        inline::serialize_document(&self.doc)
    }

    /// 整篇源码模式：把整份 markdown 装成「一个围栏块」。
    ///
    /// 为什么不另写一个文本编辑器：光标、选区、撤销、输入法、滚动、查找、
    /// 点击命中这一整套已经在 `Editor` 里跑了几百个测试，再抄一份只会两套都长歪。
    /// 代价是源码模式按代码块规则排版（等宽、不折行语义一致），且没有 markdown 着色。
    pub fn from_source(src: &str) -> Self {
        let mut doc = Document::default();
        let id = doc.alloc_id();
        let mut b = Block::new(id, BlockKind::CodeFence(None), src);
        // 不写 `source`：这个块不是文档里真实存在的围栏，别让「显形」「序列化」把它当回事
        b.source = None;
        b.fence_info = None;
        doc.blocks.push(b);
        let metrics = Metrics {
            bare_code: true,
            ..Metrics::default()
        };
        let mut e = Self::new(doc, metrics);
        e.source_mode = true;
        e
    }

    /// 源码模式下的原文：围栏块里的文本（不带围栏行）。
    pub fn source_text(&self) -> String {
        match self.doc.blocks.as_slice() {
            [b] if self.source_mode => b.text.clone(),
            _ => self.markdown(),
        }
    }

    /// 「该写回磁盘的文本」：源码模式是原文，渲染模式是重新序列化的 markdown。
    pub fn document_text(&self) -> String {
        if self.source_mode {
            self.source_text()
        } else {
            self.markdown()
        }
    }

    /// 把另一份编辑器的排版参数接过来（字号、字宽度量、行距、版心宽度…），
    /// 只保留自己这边的 `bare_code`——它是「源码模式」这一侧决定的。
    ///
    /// 源码模式来回切的时候必须走它：新建的 `Editor` 只会拿到 `Metrics::default()`，
    /// 不带窗口量出来的真实字宽；不接过来的话，切回来那一屏会按近似字宽排版，
    /// 字形和光标对不上，中文标点还会互相压住。
    pub fn inherit_metrics(&mut self, from: &Metrics) {
        self.set_metrics(from.clone());
    }

    /// 换排版参数（字号、版心、标题编号栏宽度）：整篇按新参数重排。
    /// `bare_code` 归源码模式这一侧管，外部传什么都不算。
    pub fn set_metrics(&mut self, mut metrics: Metrics) {
        metrics.bare_code = self.layout.metrics().bare_code;
        self.layout.set_metrics(metrics);
    }

    pub fn metrics(&self) -> &Metrics {
        self.layout.metrics()
    }

    /// 光标在整篇 markdown 里的字节偏移（两种模式互相切换时用来对位）
    pub fn markdown_offset(&self) -> usize {
        if self.source_mode {
            return self.caret.byte;
        }
        let (_, spans) = inline::serialize_blocks_with_spans(&self.doc.blocks);
        match spans.get(self.caret.block) {
            Some(start) => start + self.caret.byte,
            None => self.markdown().len(),
        }
    }

    /// 把整篇 markdown 的字节偏移落回「块 + 块内字节」，越界就贴到最接近的位置
    pub fn set_markdown_offset(&mut self, offset: usize) {
        if self.source_mode {
            let len = self.doc.blocks.first().map(|b| b.text.len()).unwrap_or(0);
            self.set_caret(0, offset.min(len));
            return;
        }
        let (_, spans) = inline::serialize_blocks_with_spans(&self.doc.blocks);
        let mut block = 0usize;
        for (i, start) in spans.iter().enumerate() {
            if *start <= offset {
                block = i;
            } else {
                break;
            }
        }
        let within = offset.saturating_sub(spans.get(block).copied().unwrap_or(0));
        let len = self
            .doc
            .blocks
            .get(block)
            .map(|b| b.text.len())
            .unwrap_or(0);
        self.set_caret(block, within.min(len));
    }

    pub fn active_ghost(&self) -> Vec<(usize, String)> {
        match self.doc.blocks.get(self.caret.block) {
            Some(b) if self.composition.is_none() => inline::ghost_markers(b),
            _ => Vec::new(),
        }
    }

    /// 光标块的标记，**不管有没有输入法组合串**。
    /// 组合期间排版还得按"标记占位"算，否则上屏那一刻标记重新出现、
    /// 整行文字横向跳一下；拼音本身不在文档里，不会参与语法解析。
    pub fn caret_ghost(&self) -> Vec<(usize, String)> {
        match self.doc.blocks.get(self.caret.block) {
            Some(b) => inline::ghost_markers(b),
            None => Vec::new(),
        }
    }

    /// 继续补排剩下的块（视图层每帧调一次，给个小预算）。
    /// 返回是否还有没排完的——`true` 就再要一帧。
    pub fn warm(&mut self, budget_us: u64) -> bool {
        if self.layout.pending_count() == 0 {
            return false;
        }
        let Editor { layout, doc, .. } = self;
        layout.warm(&doc.blocks, budget_us)
    }

    /// 还有多少块没精确排过（0 = 高度表已是全文真值）。
    pub fn unlaid_blocks(&self) -> usize {
        self.layout.pending_count()
    }

    /// 确保某块及其上方的块已精确排版（跳转前调，否则 `y_of` 会按未排块算成 0，
    /// 一跳到文档末尾就落到顶上）。已经全量对齐时零成本。
    pub fn ensure_laid_out(&mut self, idx: usize) {
        if self.layout.pending_count() == 0 {
            return;
        }
        let Editor { layout, doc, .. } = self;
        layout.warm_to_index(&doc.blocks, idx);
    }

    fn push_undo(&mut self, entry: Undo) {
        self.undo_stack.push(entry);
        self.redo_stack.clear();
        if self.undo_stack.len() > 512 {
            self.undo_stack.remove(0);
        }
    }

    /// 连打一串字只留一步撤销：落点相接、同一块、间隔不到 600ms 就并进上一步。
    /// `start..end` 是这次编辑在源文里的区间；上一步的落点接在区间任一端就算连续
    /// （插入接在起点、退格接在终点）。
    fn push_text_undo_merged(
        &mut self,
        idx: usize,
        before: Block,
        caret: Caret,
        start: usize,
        end: usize,
        connect: usize,
    ) {
        let contiguous = matches!(
            self.last_edit,
            Some((i, b, t)) if i == idx
                && (b == start || b == end)
                && t.elapsed() < std::time::Duration::from_millis(600)
        );
        let has_prev = matches!(self.undo_stack.last(), Some(Undo::Text { .. }));
        if contiguous && has_prev {
            // 不压新快照：上一步的 `before` 还停在整串字的开头，撤销一次全回去
            self.last_edit = Some((idx, connect, std::time::Instant::now()));
            self.redo_stack.clear();
            return;
        }
        self.last_edit = Some((idx, connect, std::time::Instant::now()));
        self.push_undo(Undo::Text { idx, before, caret });
    }

    fn touch(&mut self, idx: usize) {
        self.revision += 1;
        // 内容变了，之前记住的目标列就不作数了
        self.goal_x = None;
        if let Some(b) = self.doc.blocks.get_mut(idx) {
            b.touch();
            b.normalize_runs();
        }
        if let Some(b) = self.doc.blocks.get(idx) {
            let b = b.clone();
            self.layout.relayout(idx, &b);
        }
    }

    /// 光标换块了就把上一块「定稿」：重新解析它的行内语法与块级前缀。
    ///
    /// 打字过程里光标必须一动不动，所以不可能一边打一边重解析（`**` 一旦被
    /// 收进标记，文本就短了、光标得跟着挪）。折中的落点是**光标离开这一块**：
    /// 这时人已经不看那一行了，收标记、换样式都不会有位移感。
    ///
    /// 少了这一步，用户打完 `**粗体**` 看到的还是带星号的原文，得按一次
    /// Ctrl+/ 来回切换才变成真加粗——感受就是「编辑完了没渲染成浏览样式」。
    pub fn settle_active(&mut self) {
        if self.active_seen == Some(self.caret.block) {
            return;
        }
        let prev = self.active_seen.replace(self.caret.block);
        if let Some(p) = prev {
            if p != self.caret.block {
                self.settle_block(p);
            }
        }
    }

    /// 停手一小会儿就把光标所在块重新解析一遍（视图层每帧调）。
    ///
    /// 打字途中一个字都不能动，所以只在这三者都成立时下手：没在输入法组合、
    /// 距上次按键 ≥ `after`、这一版内容还没试过。打完 `**粗` 先不认，
    /// 等 `**` 收尾停手，星号收成标记、字变加粗，光标原地不动。
    pub fn settle_idle(&mut self, after: std::time::Duration) {
        if self.source_mode || self.composition.is_some() {
            return;
        }
        // 同一版内容只试一次，否则每帧都要序列化+解析一遍
        if self.settle_tried == self.revision {
            return;
        }
        let Some((_, _, t)) = self.last_edit else {
            return;
        };
        if t.elapsed() < after {
            return;
        }
        self.settle_tried = self.revision;
        self.settle_block(self.caret.block);
    }

    /// 把某一块的行内文本重新过一遍解析器。
    ///
    /// 只在三种情况下什么都不做：源码模式（整篇是一个围栏块）、块从没被编辑过
    /// （`source` 还在，原文要一字节不差写回）、块是对象型的（代码/公式/表格/
    /// 图片/定义行/原始块，重新解析会把它们的字段冲掉）。
    pub fn settle_block(&mut self, idx: usize) {
        if self.source_mode {
            return;
        }
        let Some(b) = self.doc.blocks.get(idx) else {
            return;
        };
        if b.source.is_some() {
            return;
        }
        if matches!(
            b.kind,
            BlockKind::CodeFence(_)
                | BlockKind::Math
                | BlockKind::Table
                | BlockKind::Image
                | BlockKind::LinkDef
                | BlockKind::FootnoteDef
                | BlockKind::Raw
        ) {
            return;
        }
        let raw = inline::serialize_block(b);
        if raw.is_empty() {
            return;
        }
        // 引用式链接 `[字][a]` 得查定义表才认得出是链接；把文档里的定义行一起喂给
        // 解析器（只在真出现引用写法时才拼，常规段落零成本）
        let mut src = raw.clone();
        if raw.contains("][") || raw.contains("[^") {
            for d in &self.doc.blocks {
                if matches!(d.kind, BlockKind::LinkDef | BlockKind::FootnoteDef) {
                    src.push('\n');
                    src.push_str(&inline::serialize_block(d));
                }
            }
        }
        let mut parsed = inline::parse_document(&src);
        if parsed.is_empty() {
            return;
        }
        let (kind, inl, _) = parsed.remove(0);
        // 段落可以升级成标题/列表/引用/分割线；其他块只更新行内样式，
        // 不改种类——前缀不在文本里，用户本来也删不掉，硬降级只会把两块搅在一起
        let adopt_kind = matches!(
            kind,
            BlockKind::Paragraph
                | BlockKind::Heading(_)
                | BlockKind::Bullet
                | BlockKind::Task(_)
                | BlockKind::Ordered(_)
                | BlockKind::Quote
                | BlockKind::ThematicBreak
                | BlockKind::Callout(_)
        ) && (b.kind == BlockKind::Paragraph || kind == b.kind);
        let indent = if matches!(kind, BlockKind::Quote | BlockKind::Callout(_)) {
            inline::quote_depth(&raw).saturating_sub(1)
        } else {
            inline::indent_level(&raw)
        };
        let b = &mut self.doc.blocks[idx];
        let changed = b.text != inl.text || b.runs != inl.runs || (adopt_kind && b.kind != kind);
        if !changed {
            return;
        }
        // 光标可能正停在这一块里（停手就重排的那条路径）。标记被收进 runs 之后
        // 文本会变短，光标得按「新串是旧串的子序列」重算，否则会跳到行尾以外
        let caret_in_block = idx == self.caret.block;
        let mapped = if caret_in_block {
            match remap_caret(&b.text, &inl.text, self.caret.byte) {
                Some(p) => Some(p),
                // 对不齐（标记字和正文撞车）就整块都不动，宁可这次不渲染
                None => return,
            }
        } else {
            None
        };
        if adopt_kind {
            b.kind = kind;
            b.indent = indent;
        }
        b.text = inl.text;
        b.runs = inl.runs;
        b.images = inl.images;
        b.links = inl.links;
        b.inline_math = inl.maths;
        b.footnotes = inl.footnotes;
        b.table = inl.table;
        b.source = None;
        if let Some(byte) = mapped {
            // 标记收走之后文本短了，光标得跟着挪到同一个字前面；
            // 选区另一端若也落在这一块，偏移同样失效了，直接放弃选区（比错位选中安全）。
            // 文本没变（只是重新跑一遍行内解析）时不能让锚点失效，否则跨块选区一帧就没了。
            self.caret.byte = byte;
            self.anchor = None;
        }
        self.revision += 1;
        self.goal_x = None;
        let b = self.doc.blocks[idx].clone();
        self.layout.invalidate(idx);
        self.layout.relayout(idx, &b);
    }

    pub fn set_caret(&mut self, block: usize, byte: usize) {
        // 普通点击/移动光标一律回到单光标；多光标只由 add_caret 显式维持
        self.extra.clear();
        // 光标走进折叠块就地展开：折叠只是排版上不给行，文本一直在，
        // 但「字打在看不见的地方」是最难受的一种 bug，所以这里强制展开
        if self
            .doc
            .blocks
            .get(block)
            .map(|b| self.layout.is_folded(b.id))
            .unwrap_or(false)
        {
            self.layout.unfold(block, &self.doc.blocks);
        }
        // 走到被折着的那一节里也一样：先展开，再落光标
        self.unfold_around(block);
        self.caret = Caret { block, byte };
        self.anchor = None;
        self.goal_x = None;
    }

    /// 折叠/展开某块（返回折叠后的状态）。非代码块返回 `None`。
    pub fn toggle_fold(&mut self, idx: usize) -> Option<bool> {
        match self.doc.blocks.get(idx) {
            Some(b) if matches!(b.kind, BlockKind::CodeFence(_)) => {
                Some(self.layout.toggle_fold(idx, &self.doc.blocks))
            }
            _ => None,
        }
    }

    /// 按块下标设定折叠态（只对代码块生效）。恢复记盘的折叠集时用，避免误折叠非代码块。
    pub fn set_fold(&mut self, idx: usize, on: bool) {
        let is_code = matches!(
            self.doc.blocks.get(idx).map(|b| &b.kind),
            Some(&BlockKind::CodeFence(_))
        );
        if is_code && self.is_folded(idx) != on {
            self.layout.toggle_fold(idx, &self.doc.blocks);
        }
    }

    pub fn is_folded(&self, idx: usize) -> bool {
        self.doc
            .blocks
            .get(idx)
            .map(|b| self.layout.is_folded(b.id))
            .unwrap_or(false)
    }

    /// 节折叠：把这一节（标题到下一个同级/更高级标题之前）收起来或展开。
    /// 只对标题有效，返回折叠后的状态。
    pub fn toggle_section_fold(&mut self, idx: usize) -> Option<bool> {
        let id = match self.doc.blocks.get(idx) {
            Some(b) if matches!(b.kind, BlockKind::Heading(_)) => b.id,
            _ => return None,
        };
        let on = match self.folded_sections.iter().position(|x| *x == id) {
            Some(p) => {
                self.folded_sections.remove(p);
                false
            }
            None => {
                self.folded_sections.push(id);
                true
            }
        };
        self.sync_section_folds();
        Some(on)
    }

    /// 这一节现在收着没有（跟着隐藏区间的头算）
    pub fn is_section_folded(&self, idx: usize) -> bool {
        self.doc
            .blocks
            .get(idx)
            .map(|b| self.folded_sections.contains(&b.id))
            .unwrap_or(false)
    }

    /// 按当前折着的标题重算隐藏集：从标题往后数，遇到同级或更高级标题就停。
    pub fn sync_section_folds(&mut self) {
        if self.folded_sections.is_empty() {
            self.layout.set_hidden(Default::default(), &self.doc.blocks);
            return;
        }
        let blocks = &self.doc.blocks;
        let mut hidden = std::collections::HashSet::new();
        for (i, b) in blocks.iter().enumerate() {
            let BlockKind::Heading(level) = b.kind else {
                continue;
            };
            if !self.folded_sections.contains(&b.id) {
                continue;
            }
            for n in &blocks[i + 1..] {
                if matches!(n.kind, BlockKind::Heading(l) if l <= level) {
                    break;
                }
                hidden.insert(n.id);
            }
        }
        self.layout.set_hidden(hidden, blocks);
    }

    /// 光标要走进去的块若正被折着，先把那一节展开——不然字会打进看不见的地方。
    fn unfold_around(&mut self, idx: usize) {
        if self.folded_sections.is_empty() {
            return;
        }
        let Some(target) = self.doc.blocks.get(idx) else {
            return;
        };
        if !self.layout.is_hidden(target.id) {
            return;
        }
        let id = target.id;
        self.folded_sections.retain(|head| {
            let Some(hi) = self.doc.blocks.iter().position(|b| b.id == *head) else {
                return false;
            };
            let BlockKind::Heading(level) = self.doc.blocks[hi].kind else {
                return false;
            };
            let covered = self.doc.blocks[hi + 1..]
                .iter()
                .take_while(|n| !matches!(n.kind, BlockKind::Heading(l) if l <= level))
                .any(|n| n.id == id);
            !covered
        });
        self.sync_section_folds();
    }

    /// 换代码块语言：改 `kind` + `fence_info` + 原始围栏行，然后重排并标记改动。
    pub fn set_fence_lang(&mut self, idx: usize, name: Option<&str>) {
        if self.read_only {
            return;
        }
        let Some(b) = self.doc.blocks.get_mut(idx) else {
            return;
        };
        if !matches!(b.kind, BlockKind::CodeFence(_)) {
            return;
        }
        b.set_fence_lang(name);
        self.revision += 1;
        let b = self.doc.blocks[idx].clone();
        self.layout.invalidate(idx);
        self.layout.relayout(idx, &b);
    }

    /// 文本被撤销、块被合并之后，光标与旁表可能还停在旧字节位上。
    /// 编辑手势进来先按光标所在块自愈一次：越界的项夹到字符边界内，runs 与文本对齐。
    /// 只处理光标块——大文档逐块扫一遍代价太高，而越界也只会在正在编辑的块上出现。
    fn heal_caret_block(&mut self) {
        if self.doc.blocks.is_empty() {
            self.doc.push(BlockKind::Paragraph, "");
        }
        let idx = self.caret.block.min(self.doc.blocks.len() - 1);
        let len = self.doc.blocks[idx].text.len();
        let byte = snap_at(&self.doc.blocks[idx].text, self.caret.byte);
        self.caret = Caret { block: idx, byte };
        let b = &mut self.doc.blocks[idx];
        for im in &mut b.images {
            im.pos = snap_at(&b.text, im.pos);
        }
        for m in &mut b.inline_math {
            m.0 = snap_at(&b.text, m.0);
        }
        for l in &mut b.links {
            l.start = snap_at(&b.text, l.start);
            l.end = snap_at(&b.text, l.end);
        }
        b.links.retain(|l| l.end > l.start);
        for f in &mut b.footnotes {
            // (0, 0, 标签) 是定义块的标签备忘，不是引用
            if f.1 > f.0 {
                f.0 = snap_at(&b.text, f.0);
                f.1 = snap_at(&b.text, f.1);
            }
        }
        let total: usize = b.runs.iter().map(|r| r.len).sum();
        if total != len {
            let style = b.runs.first().map(|r| r.style).unwrap_or_default();
            b.runs = if len == 0 {
                Vec::new()
            } else {
                vec![crate::model::Run { len, style }]
            };
        }
    }

    /// 在光标处插入文本。样式继承左邻字符（在加粗里打字保持加粗）。
    pub fn insert_text(&mut self, s: &str) {
        if self.read_only {
            return;
        }
        if s.is_empty() {
            return;
        }
        self.heal_caret_block();
        // 多光标：每处都插入同样的文本
        if self.edit_all_selections(s) {
            return;
        }
        // 表格块存的就是 TSV 文本，插字就是改文本，网格由排版层现算，无需特判
        self.delete_selection();
        let idx = self
            .caret
            .block
            .min(self.doc.blocks.len().saturating_sub(1));
        if self.doc.blocks.is_empty() {
            self.doc.push(BlockKind::Paragraph, "");
        }
        let before = self.doc.blocks[idx].clone();
        let caret_before = self.caret;
        let at = self.caret.byte.min(before.text.len());
        let style = if at == 0 {
            before.style_at(0)
        } else {
            let left = offsets::cluster_step_left(&before.text, at, 1);
            before.style_at(left)
        };
        let block = &mut self.doc.blocks[idx];
        block.text.insert_str(at, s);
        block.insert_run_at(at, style, s.len());
        // code span 里打字面反引号：模型表示不了「code 内容里还有 `」（序列化的标记
        // 会和字面字符叠在一起，行首凑够三个就成围栏头）。从反引号起断开样式，
        // 与「` 结束 code span」的直觉一致；序列化侧会把它转义成 `\``。
        if style.code {
            if let Some(cut) = s.find('`') {
                restyle_range(
                    block,
                    at + cut,
                    at + s.len(),
                    Style {
                        code: false,
                        ..style
                    },
                );
            }
        }
        block.shift_inline_after_insert(at, s.len());
        block.touch();
        self.caret = Caret {
            block: idx,
            byte: at + s.len(),
        };
        self.anchor = None;
        self.push_text_undo_merged(idx, before, caret_before, at, at + s.len(), at + s.len());
        self.touch(idx);
    }

    pub fn compose(&mut self, s: &str) {
        self.composition = if s.is_empty() {
            None
        } else {
            Some(s.to_string())
        };
    }

    pub fn commit_composition(&mut self) {
        if let Some(s) = self.composition.take() {
            self.insert_text(&s);
        }
    }

    /// 退格：块首则与上一块合并。
    pub fn backspace(&mut self) {
        if self.read_only {
            return;
        }
        if self.backspace_all() {
            return;
        }
        // 表格块首不合并：把 TSV 并进上一段会当场把表格拆散
        if self.caret.byte == 0
            && self
                .doc
                .blocks
                .get(self.caret.block)
                .map(|b| b.kind == BlockKind::Table)
                .unwrap_or(false)
        {
            return;
        }
        if self.selection_range().is_some() {
            self.delete_selection();
            return;
        }
        // 块被合并、文本被撤销回短内容时，光标与旁表可能还停在旧字节位上
        self.heal_caret_block();
        let idx = self.caret.block;
        // 提示块标记行首退格：退回普通引用（先退成 `> `，再退才拆掉引用）
        if self.caret.byte == 0 {
            if let BlockKind::Callout(_) = self.doc.blocks[idx].kind {
                let b = &mut self.doc.blocks[idx];
                b.kind = BlockKind::Quote;
                b.touch();
                self.touch(idx);
                return;
            }
        }
        if self.caret.byte > 0 {
            let before = self.doc.blocks[idx].clone();
            let caret_before = self.caret;
            let from = offsets::cluster_step_left(&before.text, self.caret.byte, 1);
            let to = self.caret.byte;
            let block = &mut self.doc.blocks[idx];
            block.text.replace_range(from..to, "");
            block.shift_inline_after_remove(from, to);
            let mut runs = block.slice_runs(0, from);
            runs.extend(block.slice_runs(to, before.text.len()));
            block.runs = runs;
            block.normalize_runs();
            block.touch();
            self.caret = Caret {
                block: idx,
                byte: from,
            };
            self.push_text_undo_merged(idx, before, caret_before, from, to, from);
            self.touch(idx);
            return;
        }
        if idx == 0 {
            return;
        }
        // 与前一块合并
        let start = idx - 1;
        let before: Vec<Block> = self.doc.blocks[start..=idx].to_vec();
        let caret_before = self.caret;
        let prev_len = self.doc.blocks[start].text.len();
        let cur = self.doc.blocks.remove(idx);
        let prev = &mut self.doc.blocks[start];
        let join = match (prev.kind, cur.kind) {
            (BlockKind::Paragraph | BlockKind::Quote, k) => {
                prev.kind = k;
                true
            }
            (k, BlockKind::Paragraph) => {
                let _ = k;
                true
            }
            _ => cur.is_mergeable(),
        };
        if join {
            let add = cur.text.clone();
            prev.text.push_str(&add);
            // 后一段的行内图片整体右移到前一段的坐标系里
            for mut im in cur.images.clone() {
                im.pos += prev_len;
                prev.images.push(im);
            }
            // 链接同理
            for mut l in cur.links.clone() {
                l.start += prev_len;
                l.end += prev_len;
                prev.links.push(l);
            }
            // 行内公式表也一起搬（它就是一个占位字符的位置）
            for (pos, src) in cur.inline_math.clone() {
                prev.inline_math.push((pos + prev_len, src));
            }
            prev.runs.extend(cur.runs);
            prev.normalize_runs();
        }
        prev.touch();
        self.caret = Caret {
            block: start,
            byte: prev_len,
        };
        self.layout.sync_len(self.doc.blocks.len());
        self.push_undo(Undo::Structure {
            start,
            before,
            count: 1,
            caret: caret_before,
        });
        self.touch(start);
    }

    /// 源码模式的回车：插换行，并按当前行补上前缀（缩进 / 引用 / 列表 / 序号）。
    ///
    /// 空条目回车 = 退出这一层，和渲染模式下的行为一致：
    /// `- ` 后面什么都没有，再回车就退成缩进，不再续一个新条目。
    fn enter_in_source(&mut self) {
        let idx = self.caret.block;
        let Some(block) = self.doc.blocks.get(idx) else {
            self.insert_text("\n");
            return;
        };
        let at = self.caret.byte.min(block.text.len());
        let text = block.text.clone();
        let line_start = text[..at].rfind('\n').map(|i| i + 1).unwrap_or(0);
        let prefix = source_continue_prefix(&text[line_start..at]);
        self.insert_text(&format!("\n{prefix}"));
    }

    /// 粘贴多行纯文本：第一行接在当前段，其余每行各起一个**普通段落**，
    /// 不续 `- ` / `1. ` / `> ` 前缀（粘进来的文本应当和原文逐行一致）。
    /// 表格、代码块和整篇源码模式里「换行」就是文本里的 `\n`，不拆块。
    pub fn paste_lines(&mut self, text: &str) {
        if self.read_only {
            return;
        }
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        self.heal_caret_block();
        let kind = self.doc.blocks.get(self.caret.block).map(|b| b.kind);
        if self.source_mode
            || matches!(kind, Some(BlockKind::Table) | Some(BlockKind::CodeFence(_)))
        {
            self.insert_text(&text);
            return;
        }
        let mut lines = text.split('\n');
        // 整次粘贴压一条撤销：中途每行都会压 Text / Structure，收尾时并成一条
        let start = self.caret.block;
        let caret_before = self.caret;
        let undo_len = self.undo_stack.len();
        let before: Vec<Block> = self.doc.blocks[start..].to_vec();
        if let Some(first) = lines.next() {
            if !first.is_empty() {
                self.insert_text(first);
            }
        }
        for line in lines {
            self.enter_plain();
            if !line.is_empty() {
                self.insert_text(line);
            }
        }
        if self.undo_stack.len() > undo_len {
            self.undo_stack.truncate(undo_len);
            let count = self.doc.blocks.len() - start;
            if count != before.len() {
                self.push_undo(Undo::Structure {
                    start,
                    count,
                    before,
                    caret: caret_before,
                });
            }
        }
    }

    /// 回车：按光标切分块，新块继承类型（列表/引用会续上）。
    pub fn enter(&mut self) {
        if self.read_only {
            return;
        }
        self.enter_inner(false);
    }

    /// 只切块、不续任何前缀：粘多行纯文本时用（源文本里的每一行就是一个新段落，
    /// 不该被续成 `- ` / `1. ` / `> `）。
    pub fn enter_plain(&mut self) {
        if self.read_only {
            return;
        }
        self.enter_inner(true);
    }

    fn enter_inner(&mut self, force_paragraph: bool) {
        self.heal_caret_block();
        // 整篇源码模式：这里是原文，不是块。回车先看当前这一行是什么，
        // 该续列表就续 `- `、该续引用就续 `> `，别让人每次手动敲前缀。
        if self.source_mode {
            self.enter_in_source();
            return;
        }
        self.delete_selection();
        // 表格里的回车是「换行 = 新增一行」，TSV 里就是插 `\n`，不能拆块
        if self.doc.blocks[self.caret.block].kind == BlockKind::Table {
            self.insert_text("\n");
            return;
        }
        // 代码块里的回车是「代码换行」，不能把 fence 拆成两个
        if let BlockKind::CodeFence(_) = self.doc.blocks[self.caret.block].kind {
            self.insert_text("\n");
            return;
        }
        self.last_edit = None;
        let idx = self.caret.block;
        let caret_before = self.caret;
        let before: Vec<Block> = self.doc.blocks[idx..=idx].to_vec();
        let at = self.caret.byte.min(self.doc.blocks[idx].text.len());
        let (head, tail) = {
            let b = &self.doc.blocks[idx];
            (b.text[..at].to_string(), b.text[at..].to_string())
        };
        let head_runs = self.doc.blocks[idx].slice_runs(0, at);
        let tail_runs = self.doc.blocks[idx].slice_runs(at, self.doc.blocks[idx].text.len());
        let kind = self.doc.blocks[idx].kind;
        // 列表 / 引用的空条目上回车 = 退出这一层，和 Typora 一致
        // （粘贴多行时只负责切块，不做「退出列表」这套判断）
        let escaped = !force_paragraph
            && matches!(
                kind,
                BlockKind::Bullet | BlockKind::Task(_) | BlockKind::Ordered(_) | BlockKind::Quote
            )
            && at == 0
            && head.trim().is_empty();
        // 标题后面回车应该接着写正文，不是又开一个标题
        let next_kind = if force_paragraph || escaped {
            BlockKind::Paragraph
        } else {
            match kind {
                BlockKind::Heading(_) => BlockKind::Paragraph,
                BlockKind::Ordered(n) => BlockKind::Ordered(n + 1),
                // 任务列表续上一个未勾选的新条目，不继承勾选状态
                BlockKind::Task(_) => BlockKind::Task(false),
                // 提示块标记行后面换行，接着写的正文就属于这个提示块
                BlockKind::Callout(_) => BlockKind::Quote,
                other => other,
            }
        };
        let cur_kind = if escaped { BlockKind::Paragraph } else { kind };

        {
            let b = &mut self.doc.blocks[idx];
            b.text = head;
            b.runs = head_runs;
            // 空条目退出列表时，当前块自己也要降级成普通段落
            b.kind = cur_kind;
            if escaped {
                b.indent = 0;
            }
            b.normalize_runs();
            b.touch();
        }
        // 切分点之后的图片跟着尾段走，坐标改成相对新块
        let tail_images: Vec<crate::model::InlineImage> = {
            let b = &mut self.doc.blocks[idx];
            let mut moved = Vec::new();
            b.images.retain(|im| {
                if im.pos >= at {
                    moved.push(crate::model::InlineImage {
                        pos: im.pos - at,
                        url: im.url.clone(),
                        alt: im.alt.clone(),
                        size: im.size,
                    });
                    false
                } else {
                    true
                }
            });
            moved
        };
        // 链接同理：跨切分点的链接被切成两段，各留在自己那段里
        let tail_links: Vec<crate::model::InlineLink> = {
            let b = &mut self.doc.blocks[idx];
            let mut moved = Vec::new();
            let mut kept = Vec::new();
            for l in b.links.drain(..) {
                if l.start >= at {
                    moved.push(crate::model::InlineLink {
                        start: l.start - at,
                        end: l.end - at,
                        href: l.href,
                        kind: l.kind,
                    });
                } else if l.end > at {
                    kept.push(crate::model::InlineLink {
                        start: l.start,
                        end: at,
                        href: l.href.clone(),
                        kind: l.kind.clone(),
                    });
                    moved.push(crate::model::InlineLink {
                        start: 0,
                        end: l.end - at,
                        href: l.href.clone(),
                        kind: l.kind,
                    });
                } else {
                    kept.push(l);
                }
            }
            b.links = kept;
            moved
        };
        let new_id = self.doc.alloc_id();
        // 行内公式：切分点之后的跟着尾段走
        let tail_math: Vec<(usize, String)> = {
            let b = &mut self.doc.blocks[idx];
            let mut moved = Vec::new();
            b.inline_math.retain(|(pos, src)| {
                if *pos >= at {
                    moved.push((*pos - at, src.clone()));
                    false
                } else {
                    true
                }
            });
            moved
        };
        let mut new_block = Block::new(new_id, next_kind, tail);
        // 新条目继承父项的层级；空条目退出列表、以及粘贴切出来的段落，
        // 层级都归零（粘贴不该把内容塞进列表缩进里）
        new_block.indent = if escaped || force_paragraph {
            0
        } else {
            self.doc.blocks[idx].indent
        };
        new_block.images = tail_images;
        new_block.inline_math = tail_math;
        new_block.links = tail_links;
        new_block.runs = tail_runs;
        new_block.normalize_runs();
        new_block.touch();
        self.doc.blocks.insert(idx + 1, new_block);
        self.caret = Caret {
            block: idx + 1,
            byte: 0,
        };
        self.anchor = None;
        self.layout.sync_len(self.doc.blocks.len());
        self.push_undo(Undo::Structure {
            start: idx,
            before,
            count: 2,
            caret: caret_before,
        });
        self.touch(idx);
        self.touch(idx + 1);
    }

    pub fn move_left(&mut self, extend: bool) {
        self.set_anchor(extend);
        self.goal_x = None;
        let b = &self.doc.blocks[self.caret.block];
        if self.caret.byte > 0 {
            self.caret.byte = offsets::cluster_step_left(&b.text, self.caret.byte, 1);
        } else if self.caret.block > 0 {
            self.caret.block -= 1;
            self.caret.byte = self.doc.blocks[self.caret.block].text.len();
        }
    }

    pub fn move_right(&mut self, extend: bool) {
        self.set_anchor(extend);
        self.goal_x = None;
        let b = &self.doc.blocks[self.caret.block];
        if self.caret.byte < b.text.len() {
            self.caret.byte = offsets::cluster_step_right(&b.text, self.caret.byte, 1);
        } else if self.caret.block + 1 < self.doc.blocks.len() {
            self.caret.block += 1;
            self.caret.byte = 0;
        }
    }

    /// 上下移动：先按当前段落的行号换行，行号出界则换块。
    pub fn move_vertical(&mut self, dir: i32, extend: bool) {
        self.set_anchor(extend);
        let i = self.caret.block;
        let kind = self.doc.blocks[i].kind;
        let layout = self.layout.get(i, &self.doc.blocks[i].clone());
        let metrics = self.layout.metrics().clone();
        let (line, _, _) = layout.locate(self.caret.byte, &metrics, kind);
        // 目标列：第一次按上下键时用当前 x，之后一直沿用，
        // 这样连续上下穿行是"沿一条竖线走"，不会每换一行就往行尾漂。
        let goal = match self.goal_x {
            Some(x) => x,
            None => {
                let x = layout.x_in_line(self.caret.byte, &self.doc.blocks[i], &metrics);
                self.goal_x = Some(x);
                x
            }
        };
        let target = line as i32 + dir;
        if target >= 0 && (target as usize) < layout.lines.len() {
            let t = target as usize;
            self.caret.byte = layout.byte_at_x(t, goal, &self.doc.blocks[i], &metrics);
        } else if dir < 0 {
            // 跨块向上：落到上一块的最后一行，同样按列还原。
            // 定义行（`[a]: url`）高度为 0、看不见，光标不能停在上面，跳过。
            let mut j = self.caret.block;
            while j > 0 {
                j -= 1;
                if self.doc.blocks[j].kind == BlockKind::LinkDef {
                    continue;
                }
                self.caret.block = j;
                let l2 = self.layout.get(j, &self.doc.blocks[j].clone());
                let last = l2.lines.len().saturating_sub(1);
                self.caret.byte = l2.byte_at_x(last, goal, &self.doc.blocks[j], &metrics);
                break;
            }
        } else if dir > 0 {
            // 跨块向下：落到下一块的第一行第一列
            let mut j = self.caret.block;
            while j + 1 < self.doc.blocks.len() {
                j += 1;
                if self.doc.blocks[j].kind == BlockKind::LinkDef {
                    continue;
                }
                self.caret.block = j;
                self.caret.byte = 0;
                break;
            }
        }
    }

    fn set_anchor(&mut self, extend: bool) {
        if extend {
            if self.anchor.is_none() {
                self.anchor = Some(self.caret);
            }
        } else {
            self.anchor = None;
        }
    }

    /// 全文搜一遍（大小写不敏感），返回 (块, 起, 止) 的源字节区间。
    /// 图片块、分隔线没有可搜文本，跳过。
    /// 全篇字数：中文按字、拉丁按词，表格单元格也算。
    ///
    /// 只依赖块模型，不依赖排版——所以没滚动到的段落也算进去，状态栏不会随视口跳数字。
    /// 光标所在章节的标题（从光标块往上找最近的标题块，含光标所在块）。
    pub fn heading_at(&self) -> Option<String> {
        if self.doc.blocks.is_empty() {
            return None;
        }
        let mut i = self.caret.block.min(self.doc.blocks.len() - 1);
        loop {
            let b = &self.doc.blocks[i];
            if let BlockKind::Heading(_) = b.kind {
                let t = b.text.trim();
                return if t.is_empty() {
                    None
                } else {
                    Some(t.to_string())
                };
            }
            if i == 0 {
                return None;
            }
            i -= 1;
        }
    }

    pub fn word_count(&self) -> usize {
        let mut n = 0;
        for b in &self.doc.blocks {
            n += crate::index::count_words(&b.text);
            if let Some(t) = &b.table {
                for c in &t.header {
                    n += crate::index::count_words(c);
                }
                for r in &t.rows {
                    for c in r {
                        n += crate::index::count_words(c);
                    }
                }
            }
        }
        n
    }

    pub fn find_all(&self, query: &str) -> Vec<(usize, usize, usize)> {
        self.find_hits(query, false)
    }

    /// 同上，`case_sensitive` 为真时按原文大小写匹配。
    pub fn find_hits(&self, query: &str, case_sensitive: bool) -> Vec<(usize, usize, usize)> {
        self.find_with(
            query,
            FindOpts {
                case_sensitive,
                ..Default::default()
            },
        )
    }

    /// 带开关的查找：大小写 / 全词 / 正则。正则写错时返回空（面板另给提示）。
    pub fn find_with(&self, query: &str, opts: FindOpts) -> Vec<(usize, usize, usize)> {
        if query.is_empty() {
            return Vec::new();
        }
        let re = match compile_regex(query, opts) {
            Ok(r) => r,
            Err(_) => return Vec::new(),
        };
        let q = if opts.case_sensitive {
            query.to_string()
        } else {
            query.to_lowercase()
        };
        let mut out = Vec::new();
        for (i, b) in self.doc.blocks.iter().enumerate() {
            if search_skips(b.kind) {
                continue;
            }
            if let Some(re) = &re {
                for m in re.find_iter(&b.text) {
                    if m.start() == m.end() {
                        continue;
                    }
                    if opts.whole_word && !whole_word_at(&b.text, m.start(), m.end()) {
                        continue;
                    }
                    out.push((i, m.start(), m.end()));
                }
                continue;
            }
            let hay = if opts.case_sensitive {
                b.text.clone()
            } else {
                b.text.to_lowercase()
            };
            // 全小写化后字节长度可能变（少数语言），所以定位到的位置要回原文校验边界
            let mut from = 0usize;
            while from + q.len() <= hay.len() {
                let Some(p) = hay[from..].find(&q) else {
                    break;
                };
                let s = from + p;
                let e = s + q.len();
                if b.text.is_char_boundary(s)
                    && b.text.is_char_boundary(e)
                    && (!opts.whole_word || whole_word_at(&b.text, s, e))
                {
                    out.push((i, s, e));
                }
                // 往后挪一个「字符」而不是一个字节：多字节字符上 +1 会切在码点中间
                from = s + hay[s..].chars().next().map_or(1, |c| c.len_utf8());
            }
        }
        out
    }

    /// 正则能不能编译（面板用来提示「正则写错了」）
    pub fn regex_valid(&self, query: &str) -> bool {
        regex::Regex::new(query).is_ok()
    }

    /// 把 `idx` 块里 `start..end` 这段换成 `with`，不压撤销（`replace_all` 用）。
    ///
    /// 文本、样式片段（runs）、图片/公式/链接的字节位置一起维护，
    /// 和 `insert_text`、`delete_selection` 走的是同一套不变量。
    fn replace_at_raw(&mut self, idx: usize, start: usize, end: usize, with: &str) -> bool {
        let Some(block) = self.doc.blocks.get(idx) else {
            return false;
        };
        if start > end || end > block.text.len() {
            return false;
        }
        let style = block.style_at(start.min(block.text.len().saturating_sub(1)));
        let total = block.text.len();
        let head = block.slice_runs(0, start);
        let tail = block.slice_runs(end, total);
        let block = &mut self.doc.blocks[idx];
        block.shift_inline_after_remove(start, end);
        block.text.replace_range(start..end, with);
        if !with.is_empty() {
            block.shift_inline_after_insert(start, with.len());
        }
        let mut runs = head;
        if !with.is_empty() {
            runs.push(crate::model::Run {
                len: with.len(),
                style,
            });
        }
        runs.extend(tail);
        block.runs = runs;
        block.normalize_runs();
        block.touch();
        true
    }

    /// 替换一处命中（`start..end` 来自 `find_all`）。压一条文本撤销，光标停在新文本之后。
    pub fn replace_range(&mut self, idx: usize, start: usize, end: usize, with: &str) -> bool {
        if self.read_only {
            return false;
        }
        if self.doc.blocks.get(idx).is_none() {
            return false;
        }
        let before = self.doc.blocks[idx].clone();
        let caret_before = self.caret;
        if !self.replace_at_raw(idx, start, end, with) {
            return false;
        }
        self.push_text_undo_merged(idx, before, caret_before, start, end, start + with.len());
        self.caret = Caret {
            block: idx,
            byte: start + with.len(),
        };
        self.anchor = None;
        self.touch(idx);
        true
    }

    /// 全文替换（大小写不敏感，规则与 `find_all` 完全一致），返回替换了几处。
    ///
    /// 整篇只压**一条**撤销：`Ctrl+Z` 一次退回替换前，不会让用户按 N 次。
    /// 自后向前改，同一块里多个命中不会让前面的偏移失效。
    pub fn replace_all(&mut self, query: &str, with: &str) -> usize {
        if self.read_only {
            return 0;
        }
        self.replace_all_with(query, with, false)
    }

    /// 与 `find_hits` 同一套匹配规则；`case_sensitive` 决定大小写。
    pub fn replace_all_with(&mut self, query: &str, with: &str, case_sensitive: bool) -> usize {
        self.replace_all_opts(
            query,
            with,
            FindOpts {
                case_sensitive,
                ..Default::default()
            },
        )
    }

    /// 带开关的整篇替换。正则模式下 `with` 可写 `$1` 这类组引用。
    pub fn replace_all_opts(&mut self, query: &str, with: &str, opts: FindOpts) -> usize {
        if self.read_only || query.is_empty() {
            return 0;
        }
        // 先收集「哪一段换成什么」，再倒序改：同一块里多个命中不会互相顶掉偏移
        let mut edits: Vec<(usize, usize, usize, String)> = Vec::new();
        if opts.regex {
            let Ok(Some(re)) = compile_regex(query, opts) else {
                return 0;
            };
            for (i, b) in self.doc.blocks.iter().enumerate() {
                if search_skips(b.kind) {
                    continue;
                }
                for caps in re.captures_iter(&b.text) {
                    let m = caps.get(0).unwrap();
                    if m.start() == m.end() {
                        continue;
                    }
                    if opts.whole_word && !whole_word_at(&b.text, m.start(), m.end()) {
                        continue;
                    }
                    let mut dst = String::new();
                    caps.expand(with, &mut dst);
                    edits.push((i, m.start(), m.end(), dst));
                }
            }
        } else {
            for (i, s, e) in self.find_with(query, opts) {
                edits.push((i, s, e, with.to_string()));
            }
        }
        if edits.is_empty() {
            return 0;
        }
        let before: Vec<Block> = self.doc.blocks.clone();
        let caret_before = self.caret;
        for (idx, s, e, rep) in edits.iter().rev() {
            self.replace_at_raw(*idx, *s, *e, rep);
        }
        self.undo_stack.push(Undo::Structure {
            start: 0,
            before,
            count: self.doc.blocks.len(),
            caret: caret_before,
        });
        self.redo_stack.clear();
        self.caret = Caret {
            block: edits[0].0,
            byte: 0,
        };
        self.anchor = None;
        for i in 0..self.doc.blocks.len() {
            self.touch(i);
        }
        edits.len()
    }

    /// 把指向 `old` 的图片地址换成 `new`，返回改了几处。
    ///
    /// 为什么不直接用 `replace_all`：查找会**故意跳过**图片块（搜索不该跳进图片 URL），
    /// 但换图床链接恰恰要改这些地方，所以单开一个入口，同时覆盖：
    /// - 图片块（整块就是 `![alt](url)`，`text` 存的就是 url）
    /// - 段落里的行内图片（URL 挂在 `Block.images` 上，正文里只有一个 `U+FFFC` 占位符，
    ///   所以不能按文本找）
    ///
    /// 和 `replace_all` 一样，整篇只压一条撤销。
    pub fn replace_image_url(&mut self, old: &str, new: &str) -> usize {
        if self.read_only {
            return 0;
        }
        if old.is_empty() || old == new {
            return 0;
        }
        let before: Vec<Block> = self.doc.blocks.clone();
        let caret_before = self.caret;
        let mut hits = 0usize;
        for i in 0..self.doc.blocks.len() {
            if matches!(self.doc.blocks[i].kind, BlockKind::Image)
                && self.doc.blocks[i].text.trim() == old.trim()
            {
                // 图片块：整块文本就是地址，改了要清掉原文，写回时才会重新生成
                self.doc.blocks[i].text = new.to_string();
                self.doc.blocks[i].source = None;
                self.touch(i);
                hits += 1;
                continue;
            }
            // 行内图片：URL 在 `Block.images` 里，正文只有一个 `U+FFFC` 占位符，按文本找不到
            let mut hit_here = 0usize;
            for im in self.doc.blocks[i].images.iter_mut() {
                if im.url.trim() == old.trim() {
                    im.url = new.to_string();
                    im.size = None; // 换地址了，尺寸得宿主重新读
                    hit_here += 1;
                }
            }
            if hit_here > 0 {
                self.doc.blocks[i].source = None;
                self.touch(i);
                hits += hit_here;
            }
        }
        if hits > 0 {
            self.undo_stack.push(Undo::Structure {
                start: 0,
                before,
                count: self.doc.blocks.len(),
                caret: caret_before,
            });
            self.redo_stack.clear();
            for i in 0..self.doc.blocks.len() {
                self.touch(i);
            }
        }
        hits
    }

    /// 光标所在块若是表格就给它。
    fn table_block(&self) -> Option<&Block> {
        let b = self.doc.blocks.get(self.caret.block)?;
        (b.kind == BlockKind::Table).then_some(b)
    }

    fn jump_caret(&mut self, byte: usize) {
        self.caret.byte = byte;
        self.anchor = None;
        self.goal_x = None;
        self.reveal_caret();
    }

    /// 表格里的 Tab / Shift+Tab：跳到相邻格，末格 Tab 补一行。返回是否吃掉了这个键。
    pub fn table_tab(&mut self, back: bool) -> bool {
        let Some(b) = self.table_block() else {
            return false;
        };
        let text = b.text.clone();
        let target = if back {
            crate::table::prev_cell(&text, self.caret.byte)
        } else {
            crate::table::next_cell(&text, self.caret.byte)
        };
        match target {
            Some(byte) => self.jump_caret(byte),
            None if !back => {
                let last = text.matches('\n').count();
                self.rewrite_table(crate::table::insert_row(&text, last), (last + 1, 0));
            }
            None => {}
        }
        true
    }

    /// 表格的行列增删。
    pub fn table_edit(&mut self, op: TableOp) -> bool {
        if self.read_only {
            return false;
        }
        let Some(b) = self.table_block() else {
            return false;
        };
        let text = b.text.clone();
        let (row, col) = crate::table::cell(&text, self.caret.byte);
        let (tsv, at) = match op {
            TableOp::RowBelow => (crate::table::insert_row(&text, row), (row + 1, col)),
            // 光标在表头时插到表头之后：表头只能有一个
            TableOp::RowAbove => {
                let after = row.saturating_sub(1);
                (crate::table::insert_row(&text, after), (after + 1, col))
            }
            TableOp::DeleteRow => match crate::table::delete_row(&text, row) {
                Some(t) => (t, (row.saturating_sub(1), col)),
                None => return false,
            },
            TableOp::ColLeft => (crate::table::insert_col(&text, col), (row, col)),
            TableOp::ColRight => (crate::table::insert_col(&text, col + 1), (row, col + 1)),
            TableOp::DeleteCol => match crate::table::delete_col(&text, col) {
                Some(t) => (t, (row, col.saturating_sub(1))),
                None => return false,
            },
        };
        self.rewrite_table(tsv, at);
        true
    }

    /// 光标所在块之后插一张 `cols` 列空表，光标落在表头首格。
    pub fn insert_table(&mut self, cols: usize) {
        if self.read_only {
            return;
        }
        self.insert_block_after(BlockKind::Table, &crate::table::empty(cols));
    }

    fn insert_block_after(&mut self, kind: BlockKind, text: &str) {
        let after = self.caret.block;
        let caret_before = self.caret;
        let id = self.doc.alloc_id();
        let mut block = Block::new(id, kind, text);
        if kind == BlockKind::Table {
            block.table = Some(crate::model::Table::from_tsv(text, Vec::new()));
        }
        self.doc.blocks.insert(after + 1, block);
        self.caret = Caret {
            block: after + 1,
            byte: 0,
        };
        self.anchor = None;
        self.layout.sync_len(self.doc.blocks.len());
        self.push_undo(Undo::Structure {
            start: after + 1,
            before: Vec::new(),
            count: 1,
            caret: caret_before,
        });
        self.touch(after + 1);
        self.reveal_caret();
    }

    /// 整块换掉表格文本：网格重解、撤销走 `Structure`、光标落到指定格起点。
    fn rewrite_table(&mut self, tsv: String, at: (usize, usize)) {
        let idx = self.caret.block;
        let caret_before = self.caret;
        let before = self.doc.blocks[idx].clone();
        let aligns = before
            .table
            .as_ref()
            .map(|t| t.aligns.clone())
            .unwrap_or_default();
        {
            let b = &mut self.doc.blocks[idx];
            b.table = Some(crate::model::Table::from_tsv(&tsv, aligns));
            b.text = tsv;
            b.source = None;
        }
        self.last_edit = None;
        self.push_undo(Undo::Structure {
            start: idx,
            before: vec![before],
            count: 1,
            caret: caret_before,
        });
        self.touch(idx);
        let byte = crate::table::span(&self.doc.blocks[idx].text, at.0, at.1).0;
        self.jump_caret(byte);
    }

    /// Tab：在光标处插 4 个空格。空格进的是文本，所以撤销、序列化都天然一致。
    pub fn indent(&mut self) {
        if self.read_only {
            return;
        }
        // 列表项上的 Tab 是「降一级」而不是插 4 个空格：列表符号在渲染层被
        // 前缀吃掉，插进去的空格在界面上完全看不见，按下去像没反应。
        // 层级是排版属性，改它才是所见即所得。
        if self.nestable().is_some() {
            self.set_indent(self.doc.blocks[self.caret.block].indent + 1);
            return;
        }
        self.insert_text("    ");
    }

    /// 这一块能不能调层级：列表项，或已经在缩进里的段落（列表的续段）。
    fn nestable(&self) -> Option<u8> {
        let b = self.doc.blocks.get(self.caret.block)?;
        match b.kind {
            BlockKind::Bullet | BlockKind::Ordered(_) | BlockKind::Task(_) => Some(b.indent),
            BlockKind::Paragraph if b.indent > 0 => Some(b.indent),
            _ => None,
        }
    }

    /// 改一块的嵌套层数（夹在 0..=6）。文本一个字节都不动，纯结构编辑。
    fn set_indent(&mut self, level: u8) {
        let idx = self.caret.block;
        let level = level.min(6);
        let caret_before = self.caret;
        let before = self.doc.blocks[idx].clone();
        if before.indent == level {
            return;
        }
        let block = &mut self.doc.blocks[idx];
        block.indent = level;
        block.touch();
        self.last_edit = None;
        self.layout.sync_len(self.doc.blocks.len());
        self.push_undo(Undo::Structure {
            start: idx,
            before: vec![before],
            count: 1,
            caret: caret_before,
        });
        self.touch(idx);
    }

    /// 勾选 / 取消勾选任务列表项。
    ///
    /// 只翻 `BlockKind::Task` 的布尔位，`text` 一个字节都不动，
    /// 所以偏移量、行内样式、图片链接全都不用维护；撤销走 `Undo::Structure`
    /// （它本来就是「整块替换」的语义，正好装得下类型变化）。
    pub fn toggle_task(&mut self, idx: usize) {
        if self.read_only {
            return;
        }
        let Some(b) = self.doc.blocks.get(idx) else {
            return;
        };
        let BlockKind::Task(done) = b.kind else {
            return;
        };
        let caret_before = self.caret;
        let before = vec![b.clone()];
        let block = &mut self.doc.blocks[idx];
        block.kind = BlockKind::Task(!done);
        block.touch();
        self.last_edit = None;
        self.layout.sync_len(self.doc.blocks.len());
        self.push_undo(Undo::Structure {
            start: idx,
            before,
            count: 1,
            caret: caret_before,
        });
        self.touch(idx);
    }

    /// Shift+Tab：块首最多吃掉 4 个前导空格。
    pub fn outdent(&mut self) {
        if self.read_only {
            return;
        }
        // 列表里降过级的项：Shift+Tab 先退一层，退到底了才去吃前导空格
        if let Some(level) = self.nestable() {
            if level > 0 {
                self.set_indent(level - 1);
                return;
            }
        }
        let idx = self.caret.block;
        let b = &self.doc.blocks[idx];
        let n = b.text.chars().take_while(|c| *c == ' ').count().min(4);
        if n == 0 {
            return;
        }
        let caret_before = self.caret;
        let before = b.clone();
        let block = &mut self.doc.blocks[idx];
        block.text.replace_range(0..n, "");
        let mut runs = block.slice_runs(0, 0);
        runs.extend(block.slice_runs(n, before.text.len()));
        block.runs = runs;
        block.shift_inline_after_remove(0, n);
        block.normalize_runs();
        block.touch();
        self.caret.byte = self.caret.byte.saturating_sub(n);
        self.last_edit = None;
        self.push_undo(Undo::Text {
            idx,
            before,
            caret: caret_before,
        });
        self.touch(idx);
    }

    /// 智能 Home：先到当前折行的行首，已经在行首就回到段落首。
    pub fn move_line_start(&mut self, extend: bool) {
        self.set_anchor(extend);
        self.goal_x = None;
        let i = self.caret.block;
        let metrics = self.layout.metrics().clone();
        let layout = self.layout.get(i, &self.doc.blocks[i].clone());
        let (line, _, _) = layout.locate(self.caret.byte, &metrics, self.doc.blocks[i].kind);
        let line_start = layout.lines.get(line).map(|l| l.start).unwrap_or(0);
        self.caret.byte = if self.caret.byte > line_start {
            line_start
        } else {
            0
        };
    }

    /// 智能 End：先到当前折行的行尾，已经在行尾就到段落尾。
    pub fn move_line_end(&mut self, extend: bool) {
        self.set_anchor(extend);
        self.goal_x = None;
        let i = self.caret.block;
        let metrics = self.layout.metrics().clone();
        let layout = self.layout.get(i, &self.doc.blocks[i].clone());
        let (line, _, _) = layout.locate(self.caret.byte, &metrics, self.doc.blocks[i].kind);
        let (line_end, text_len) = {
            let l = layout.lines.get(line);
            (l.map(|l| l.end).unwrap_or(0), self.doc.blocks[i].text.len())
        };
        self.caret.byte = if self.caret.byte < line_end {
            line_end
        } else {
            text_len
        };
    }

    /// 整篇开头 / 结尾。大文档末尾那块可能还没排，调用方负责把它补出来再滚。
    pub fn move_doc_edge(&mut self, end: bool, extend: bool) {
        self.set_anchor(extend);
        self.goal_x = None;
        if end {
            let last = self.doc.blocks.len().saturating_sub(1);
            self.caret = Caret {
                block: last,
                byte: self.doc.blocks.get(last).map(|b| b.text.len()).unwrap_or(0),
            };
        } else {
            self.caret = Caret { block: 0, byte: 0 };
        }
    }

    /// 先把末尾那块的排版补出来（大文档懒排版下总高度才算准），再滚到光标
    pub fn reveal_doc_end(&mut self) {
        let last = self.doc.blocks.len().saturating_sub(1);
        self.ensure_laid_out(last);
        self.reveal_caret();
    }

    pub fn selection_range(&self) -> Option<(Caret, Caret)> {
        let a = self.anchor?;
        let b = self.caret;
        if a == b {
            return None;
        }
        if (a.block, a.byte) < (b.block, b.byte) {
            Some((a, b))
        } else {
            Some((b, a))
        }
    }

    /// 所有选区（含主选区），用来一次改多处
    pub fn all_ranges(&self) -> Vec<(Caret, Caret)> {
        let mut v = self.extra.clone();
        v.push(self.selection_range().unwrap_or((self.caret, self.caret)));
        v
    }

    /// 多光标：在主光标之外再落一枚（Ctrl+点击）。主选区不为空时整段一起带过去。
    pub fn add_caret(&mut self, block: usize, byte: usize) {
        if self.read_only {
            return;
        }
        let prev = self.selection_range().unwrap_or((self.caret, self.caret));
        let target = Caret { block, byte };
        if prev.0 == target && prev.1 == target {
            return;
        }
        let keep = std::mem::take(&mut self.extra);
        self.set_caret(block, byte);
        self.extra = keep;
        if !self.extra.contains(&prev) {
            self.extra.push(prev);
        }
    }

    pub fn clear_extra(&mut self) {
        self.extra.clear();
    }

    /// `Ctrl+D`：光标处没有选区就先选这个词；已有的选区按次选中下一处同样的词。
    pub fn select_next_occurrence(&mut self) {
        let Some((a, h)) = self.selection_range() else {
            self.select_word();
            return;
        };
        if a.block != h.block || a.byte >= h.byte {
            return;
        }
        let needle = self
            .doc
            .blocks
            .get(a.block)
            .map(|b| b.text[a.byte..h.byte].to_string())
            .unwrap_or_default();
        if needle.is_empty() {
            return;
        }
        // 先从主选区之后往下找，到文末没找到再绕回开头
        let mut found: Option<(usize, usize)> = None;
        'outer: for round in 0..2 {
            for (off, b) in self.doc.blocks.iter().enumerate() {
                let from = if round == 0 && off == a.block {
                    h.byte
                } else {
                    0
                };
                if from >= b.text.len() || !b.text.is_char_boundary(from) {
                    continue;
                }
                if let Some(p) = b.text[from..].find(&needle) {
                    found = Some((off, from + p));
                    break 'outer;
                }
            }
        }
        let Some((bi, by)) = found else {
            return;
        };
        let next = (
            Caret {
                block: bi,
                byte: by,
            },
            Caret {
                block: bi,
                byte: by + needle.len(),
            },
        );
        if next == (a, h) || self.extra.contains(&next) {
            return;
        }
        if !self.extra.contains(&(a, h)) {
            self.extra.push((a, h));
        }
        self.anchor = Some(next.0);
        self.caret = next.1;
    }

    /// 多选区里能落地的区间：(块, 起, 止)，只取同块且边界合法的
    fn selected_spans(&self) -> Vec<(usize, usize, usize)> {
        self.all_ranges()
            .into_iter()
            .filter(|(a, h)| a.block == h.block && a.byte <= h.byte)
            .filter_map(|(a, h)| {
                let len = self.doc.blocks.get(a.block)?.text.len();
                (h.byte <= len).then_some((a.block, a.byte, h.byte))
            })
            .collect()
    }

    /// 批量改完收尾：副光标收起、整批算一条撤销、光标落在最靠前的编辑处
    fn commit_batch(
        &mut self,
        before: Vec<Block>,
        caret_before: Caret,
        landing: Option<Caret>,
    ) -> bool {
        self.extra.clear();
        let Some(landing) = landing else {
            return false;
        };
        self.undo_stack.push(Undo::Structure {
            start: 0,
            before,
            count: self.doc.blocks.len(),
            caret: caret_before,
        });
        self.redo_stack.clear();
        self.caret = landing;
        self.anchor = None;
        self.revision += 1;
        true
    }

    /// 多光标编辑：每处选区都换成 `s`，整批压一条撤销。
    /// 自后向前改，前面的改动不会让后面的字节偏移失效。
    fn edit_all_selections(&mut self, s: &str) -> bool {
        if self.read_only || self.extra.is_empty() {
            return false;
        }
        let mut spans = self.selected_spans();
        if spans.len() < 2 {
            return false;
        }
        spans.sort_by_key(|(block, from, _)| (Reverse(*block), Reverse(*from)));
        spans.dedup();
        let before: Vec<Block> = self.doc.blocks.clone();
        let caret_before = self.caret;
        let mut landing = None;
        for (block, from, to) in &spans {
            if self.replace_at_raw(*block, *from, *to, s) {
                landing = Some(Caret {
                    block: *block,
                    byte: from + s.len(),
                });
            }
        }
        self.commit_batch(before, caret_before, landing)
    }

    /// 多光标退格：每处各删光标前一个字（有选区则删选区），整批一条撤销。
    /// 块首跨块合并这种结构改动不在多光标里做，留给单光标路径。
    fn backspace_all(&mut self) -> bool {
        if self.read_only || self.extra.is_empty() {
            return false;
        }
        let mut spans: Vec<(usize, usize, usize)> = self
            .selected_spans()
            .into_iter()
            .filter_map(|(block, from, to)| {
                if from < to {
                    Some((block, from, to))
                } else if to > 0 {
                    let text = &self.doc.blocks[block].text;
                    Some((block, offsets::cluster_step_left(text, to, 1), to))
                } else {
                    None
                }
            })
            .collect();
        if spans.is_empty() {
            return false;
        }
        spans.sort_by_key(|(block, from, _)| (Reverse(*block), Reverse(*from)));
        spans.dedup();
        let before: Vec<Block> = self.doc.blocks.clone();
        let caret_before = self.caret;
        let mut landing = None;
        for (block, from, to) in spans {
            if self.replace_at_raw(block, from, to, "") {
                landing = Some(Caret { block, byte: from });
            }
        }
        self.commit_batch(before, caret_before, landing)
    }

    fn delete_selection(&mut self) {
        let Some((from, to)) = self.selection_range() else {
            return;
        };
        if from.block == to.block {
            let before = self.doc.blocks[from.block].clone();
            let caret_before = self.caret;
            let block = &mut self.doc.blocks[from.block];
            block.text.replace_range(from.byte..to.byte, "");
            block.shift_inline_after_remove(from.byte, to.byte);
            let mut runs = block.slice_runs(0, from.byte);
            runs.extend(block.slice_runs(to.byte, before.text.len()));
            block.runs = runs;
            block.normalize_runs();
            block.touch();
            self.push_text_undo_merged(
                from.block,
                before,
                caret_before,
                from.byte,
                to.byte,
                from.byte,
            );
            self.caret = from;
            self.anchor = None;
            self.touch(from.block);
        }
    }

    pub fn undo(&mut self) {
        if self.read_only {
            return;
        }
        let Some(op) = self.undo_stack.pop() else {
            return;
        };
        match &op {
            Undo::Text { idx, before, caret } => {
                let after = self.doc.blocks[*idx].clone();
                self.doc.blocks[*idx] = before.clone();
                self.caret = *caret;
                self.redo_stack.push(Undo::Text {
                    idx: *idx,
                    before: after,
                    caret: *caret,
                });
                self.touch(*idx);
            }
            Undo::Structure {
                start,
                before,
                count,
                caret,
            } => {
                let e = (*start + *count).min(self.doc.blocks.len());
                let after: Vec<Block> = self.doc.blocks[*start..e].to_vec();
                self.doc.blocks.splice(*start..e, before.clone());
                self.caret = *caret;
                self.layout.sync_len(self.doc.blocks.len());
                self.redo_stack.push(Undo::Structure {
                    start: *start,
                    before: after,
                    count: before.len(),
                    caret: *caret,
                });
                for i in *start..(*start + before.len()).min(self.doc.blocks.len()) {
                    self.touch(i);
                }
            }
        }
        self.anchor = None;
    }

    pub fn redo(&mut self) {
        if self.read_only {
            return;
        }
        let Some(op) = self.redo_stack.pop() else {
            return;
        };
        match &op {
            Undo::Text { idx, before, caret } => {
                let after = self.doc.blocks[*idx].clone();
                self.doc.blocks[*idx] = before.clone();
                self.caret = *caret;
                self.undo_stack.push(Undo::Text {
                    idx: *idx,
                    before: after,
                    caret: *caret,
                });
                self.touch(*idx);
            }
            Undo::Structure {
                start,
                before,
                count,
                caret,
            } => {
                let e = (*start + *count).min(self.doc.blocks.len());
                let after: Vec<Block> = self.doc.blocks[*start..e].to_vec();
                self.doc.blocks.splice(*start..e, before.clone());
                self.caret = *caret;
                self.layout.sync_len(self.doc.blocks.len());
                self.undo_stack.push(Undo::Structure {
                    start: *start,
                    before: after,
                    count: before.len(),
                    caret: *caret,
                });
                for i in *start..(*start + before.len()).min(self.doc.blocks.len()) {
                    self.touch(i);
                }
            }
        }
    }

    /// 给选区套样式（Cmd/Ctrl+B 等）。
    /// 文本变换（大小写 / 全半角 / 空白 / 行序）。作用在选区上；没有选区就整块。
    /// 选区跨块时逐块处理，块顺序不动——跨块重排属于「移动整节」，不在这里做。
    pub fn transform_selection(&mut self, t: crate::transform::Transform) -> bool {
        if self.read_only {
            return false;
        }
        let (a, b) = match self.selection_range() {
            Some(r) => r,
            None => {
                let idx = self
                    .caret
                    .block
                    .min(self.doc.blocks.len().saturating_sub(1));
                let len = self.doc.blocks.get(idx).map(|x| x.text.len()).unwrap_or(0);
                (
                    Caret {
                        block: idx,
                        byte: 0,
                    },
                    Caret {
                        block: idx,
                        byte: len,
                    },
                )
            }
        };
        let mut changed = false;
        // 从后往前改：后面块的字节偏移不会被前面的替换扰动
        for idx in (a.block..=b.block.min(self.doc.blocks.len().saturating_sub(1))).rev() {
            let Some(block) = self.doc.blocks.get(idx) else {
                continue;
            };
            let len = block.text.len();
            let text = block.text.clone();
            let (s, e) = if a.block == b.block {
                (a.byte, b.byte)
            } else if idx == a.block {
                (a.byte, len)
            } else if idx == b.block {
                (0, b.byte)
            } else {
                (0, len)
            };
            let s = s.min(len);
            let e = e.min(len).max(s);
            if s == e {
                continue;
            }
            let new = crate::transform::apply(&text[s..e], t);
            if new != text[s..e] {
                changed |= self.replace_range(idx, s, e, &new);
            }
        }
        changed
    }

    pub fn toggle_style(&mut self, f: impl Fn(Style) -> Style) {
        if self.read_only {
            return;
        }
        let (from, to) = self.selection_range().unwrap_or((self.caret, self.caret));
        if from.block != to.block {
            return;
        }
        let idx = from.block;
        let before = self.doc.blocks[idx].clone();
        let caret = self.caret;
        {
            let b = &mut self.doc.blocks[idx];
            let mut acc = 0usize;
            let mut runs = Vec::with_capacity(b.runs.len() + 2);
            for r in &b.runs {
                let s = acc;
                let e = acc + r.len;
                acc = e;
                if e <= from.byte || s >= to.byte.max(from.byte + 1) {
                    runs.push(r.clone());
                    continue;
                }
                let a = from.byte.max(s);
                let z = to.byte.max(a + 1).min(e);
                if a > s {
                    runs.push(crate::model::Run {
                        len: a - s,
                        style: r.style,
                    });
                }
                runs.push(crate::model::Run {
                    len: z - a,
                    style: f(r.style),
                });
                if z < e {
                    runs.push(crate::model::Run {
                        len: e - z,
                        style: r.style,
                    });
                }
            }
            b.runs = runs;
            b.normalize_runs();
            b.touch();
        }
        self.push_undo(Undo::Text { idx, before, caret });
        self.touch(idx);
    }

    /// 视口内可见块
    pub fn visible(&mut self) -> Vec<(usize, f64)> {
        self.layout
            .visible(&self.doc.blocks, self.scroll, self.viewport_height)
    }

    pub fn scroll_by(&mut self, dy: f64) {
        let mut max = (self.layout.total_height() - self.viewport_height).max(0.0);
        // 大文档还在补排：滚到「当前已知的底」时顺手把后面几屏排出来。
        // 不这么做的话滚动条会卡在半路——总高度只统计到已排过的块。
        if dy > 0.0 && self.scroll + dy > max + 1.0 && self.layout.pending_count() > 0 {
            let target = self.layout.total_height() + self.viewport_height * 4.0;
            let Editor { layout, doc, .. } = self;
            layout.warm_until(&doc.blocks, target);
            max = (self.layout.total_height() - self.viewport_height).max(0.0);
        }
        self.scroll = (self.scroll + dy).clamp(0.0, max);
    }

    /// 把光标滚进视口
    pub fn reveal_caret(&mut self) {
        // 大文档还在补排时，光标块的 y 可能按「未排 = 0 高」算出来，先把它上方补齐
        self.ensure_laid_out(self.caret.block);
        let mut y = self.layout.y_of(self.caret.block);
        let mut h = self.layout.height_of(self.caret.block);
        // 源码模式整篇只有一个块：按块顶/块底滚，等于「永远跳到文首或文末」。
        // 这里把光标换算成块内的行顶 y，用户切过去还停在原来那一行。
        if self.source_mode {
            if let Some(l) = self.layout.cache_peek(self.caret.block) {
                let (line, _, ly) = l.locate(
                    self.caret.byte,
                    self.layout.metrics(),
                    BlockKind::CodeFence(None),
                );
                y += ly as f64;
                h = l
                    .lines
                    .get(line)
                    .map(|ln| ln.h as f64)
                    .unwrap_or(h)
                    .max(1.0);
            }
        }
        if y < self.scroll {
            self.scroll = y;
        } else if y + h > self.scroll + self.viewport_height {
            self.scroll = y + h - self.viewport_height;
        }
    }
}

/// 解析只会**删掉**标记字符（`**`、`` ` ``、`[`…），不会插入或改写正文，
/// 所以新串一定是旧串的子序列。按这个贪心对齐把旧光标位置换算到新串：
/// 返回「旧位置之前有多少个字节落进了新串」。对不齐就返回 `None`（调用方放弃这次重排）。
fn remap_caret(old: &str, new: &str, old_pos: usize) -> Option<usize> {
    let nb = new.as_bytes();
    let mut ni = 0usize;
    for (oi, ch) in old.char_indices() {
        if oi >= old_pos {
            return Some(ni);
        }
        let mut buf = [0u8; 4];
        let cb = ch.encode_utf8(&mut buf).as_bytes();
        if ni + cb.len() <= nb.len() && &nb[ni..ni + cb.len()] == cb {
            ni += cb.len();
        }
    }
    // 走完旧串还没把新串吃干净：说明有字符对不上，别再猜
    if ni == new.len() { Some(ni) } else { None }
}

/// 源码模式下回车要续的前缀：看完当前行是什么，决定下一行该带什么。
///
/// 规则（和渲染模式 `enter()` 的块级继承一一对应）：
/// - 行首缩进原样保留；
/// - 引用 `> ` / `> > ` 逐层续上，内容空了就退一层；
/// - 列表 `- ` `* ` `+ ` 续同一个符号，任务项 `- [ ] ` 续未勾选的新项；
/// - 有序列表 `3. ` / `3) ` 续下一个号；
/// - 都没有就是普通文字，不补任何东西。
pub fn source_continue_prefix(line: &str) -> String {
    let indent_len = line.len() - line.trim_start_matches([' ', '\t']).len();
    let indent = &line[..indent_len];
    let mut rest = &line[indent_len..];

    // 引用层：每层一个 `>` 加可选空格
    let mut quote = String::new();
    let mut quote_levels = 0usize;
    while let Some(after) = rest.strip_prefix('>') {
        quote.push_str("> ");
        quote_levels += 1;
        rest = after.strip_prefix(' ').unwrap_or(after);
    }

    // 列表 / 任务 / 有序：只认一层
    let (list, content) = split_list_marker(rest);
    // 条目本身是空的：撤掉最内层那一级（列表撤标记，引用退一层）
    if content.trim().is_empty() {
        if !list.is_empty() {
            return format!("{indent}{quote}");
        }
        if quote_levels > 0 {
            let mut q = "> ".repeat(quote_levels - 1);
            if q.is_empty() {
                return indent.to_string();
            }
            q.pop();
            return format!("{indent}{q}");
        }
        return indent.to_string();
    }

    format!("{indent}{quote}{list}")
}

/// 切出列表标记与余下内容：返回（要续的标记, 余下内容）。
fn split_list_marker(s: &str) -> (String, &str) {
    for bullet in ["- ", "* ", "+ "] {
        if let Some(rest) = s.strip_prefix(bullet) {
            // 任务项：`- [ ] x` / `- [x] x`
            for (boxed, out) in [("[ ] ", "- [ ] "), ("[x] ", "- [ ] "), ("[X] ", "- [ ] ")] {
                if let Some(after) = rest.strip_prefix(boxed) {
                    return (out.to_string(), after);
                }
            }
            return (bullet.to_string(), rest);
        }
    }
    // 有序列表：`12. x` / `12) x`
    let digits = s.len() - s.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    if digits > 0 {
        let (num, after) = s.split_at(digits);
        for sep in [". ", ") "] {
            if let Some(rest) = after.strip_prefix(sep) {
                let next = num.parse::<u64>().map(|n| n + 1).unwrap_or(1);
                return (format!("{next}{sep}"), rest);
            }
        }
    }
    (String::new(), s)
}

// ---------- 选区语义、格式键、复制切片、自动配对 ----------
//
// 这一组是「手感层」的骨架：Typora 那几个格式键与选区键都落在选中范围上，
// 所以先有一套统一的「选区 → 块切片」口径，复制（HTML/Markdown 两种味道）、
// 加样式、改标题、清格式全都复用它，避免每处各写一遍字节运算。

impl Editor {
    /// 选区覆盖到的块。整块选中的原样克隆（保留 `source`，写回还是一字节不差），
    /// 首尾部分选中的按字节切出来（图片/公式/链接/脚注的偏移一起平移）。
    pub fn sliced_span(&self, a: Caret, b: Caret) -> Vec<Block> {
        let mut out = Vec::new();
        for i in a.block..=b.block.min(self.doc.blocks.len().saturating_sub(1)) {
            let Some(blk) = self.doc.blocks.get(i) else {
                break;
            };
            let len = blk.text.len();
            let start = if i == a.block { a.byte.min(len) } else { 0 };
            let end = if i == b.block { b.byte.min(len) } else { len };
            if start == 0 && end == len {
                out.push(blk.clone());
                continue;
            }
            // 表格/对象块没法按字节切：部分选中就先跳过，别切出一个坏模型
            if matches!(
                blk.kind,
                BlockKind::Table
                    | BlockKind::Image
                    | BlockKind::Math
                    | BlockKind::ThematicBreak
                    | BlockKind::Raw
            ) {
                continue;
            }
            if start >= end {
                continue;
            }
            let mut c = blk.clone();
            c.source = None;
            c.text = blk.text[start..end].to_string();
            c.runs = blk.slice_runs(start, end);
            c.normalize_runs();
            c.images = blk
                .images
                .iter()
                .filter(|im| im.pos >= start && im.pos < end)
                .map(|im| crate::model::InlineImage {
                    pos: im.pos - start,
                    ..im.clone()
                })
                .collect();
            c.inline_math = blk
                .inline_math
                .iter()
                .filter(|(p, _)| *p >= start && *p < end)
                .map(|(p, s)| (p - start, s.clone()))
                .collect();
            c.links = blk
                .links
                .iter()
                .filter(|l| l.end > start && l.start < end)
                .map(|l| crate::model::InlineLink {
                    start: l.start.saturating_sub(start),
                    end: l.end.saturating_sub(start),
                    ..l.clone()
                })
                .collect();
            c.footnotes = blk
                .footnotes
                .iter()
                .filter(|(s, e, _)| *e > start && *s < end)
                .map(|(s, e, l)| (s.saturating_sub(start), e.saturating_sub(start), l.clone()))
                .collect();
            out.push(c);
        }
        out
    }

    /// 复制用的 Markdown：没选区就是整篇，有选区就是选中那几块。
    pub fn copy_markdown(&self) -> String {
        // 多选区：每处各取一段，按行拼起来（每段仍按单选区的规则取块内文本）
        if !self.extra.is_empty() {
            let parts: Vec<&str> = self
                .selected_spans()
                .into_iter()
                .filter(|(_, from, to)| from < to)
                .map(|(block, from, to)| &self.doc.blocks[block].text[from..to])
                .collect();
            if !parts.is_empty() {
                return parts.join("\n");
            }
        }
        match self.selection_range() {
            None => self.markdown(),
            Some((a, b)) => {
                let blocks = self.sliced_span(a, b);
                // 空块只是段落之间的「空行」占位，复制出去不该多出空行
                let blocks: Vec<&Block> = blocks
                    .iter()
                    .filter(|b| {
                        !b.text.is_empty() || b.source.as_deref().is_some_and(|s| !s.is_empty())
                    })
                    .collect();
                let mut out = String::new();
                for (i, blk) in blocks.iter().enumerate() {
                    if i > 0 {
                        // 两个列表项之间单换行，只要有一头不是列表项就空一行
                        let both_list = matches!(
                            blocks[i - 1].kind,
                            BlockKind::Bullet | BlockKind::Task(_) | BlockKind::Ordered(_)
                        ) && matches!(
                            blk.kind,
                            BlockKind::Bullet | BlockKind::Task(_) | BlockKind::Ordered(_)
                        );
                        out.push_str(if both_list { "\n" } else { "\n\n" });
                    }
                    out.push_str(&inline::serialize_block(blk));
                }
                out
            }
        }
    }

    /// 复制用的 HTML 片段（不带 `<head>`，粘进 Word/网页时保留结构）。
    pub fn copy_html(&self) -> String {
        match self.selection_range() {
            None => crate::export::body_html(&self.doc),
            Some((a, b)) => {
                let blocks: Vec<Block> = self
                    .sliced_span(a, b)
                    .into_iter()
                    .filter(|b| {
                        !b.text.is_empty() || b.source.as_deref().is_some_and(|s| !s.is_empty())
                    })
                    .collect();
                if blocks.is_empty() {
                    return String::new();
                }
                crate::export::body_html(&Document::from_blocks(blocks))
            }
        }
    }

    /// `Ctrl+D`：选中光标所在的词（中文按连续汉字/字母数字算一个词）。
    pub fn select_word(&mut self) {
        let idx = self.caret.block;
        let Some(blk) = self.doc.blocks.get(idx) else {
            return;
        };
        let text = &blk.text;
        let at = self.caret.byte.min(text.len());
        let word = |c: char| c.is_alphanumeric() || c == '_' || c == '-';
        // 光标右边先找，找不到就在左边找（停在词尾时选的是前一个词）
        let mut start = at;
        let mut end = at;
        if let Some((p, c)) = text[..at].char_indices().next_back() {
            if word(c) {
                start = p;
                end = at;
            }
        }
        if end == start {
            if let Some((p, c)) = text[at..].char_indices().next() {
                if word(c) {
                    start = at;
                    end = at + p + c.len_utf8();
                }
            }
        }
        while let Some((p, c)) = text[..start].char_indices().next_back() {
            if !word(c) {
                break;
            }
            start = p;
        }
        while let Some((p, c)) = text[end..].char_indices().next() {
            if !word(c) {
                break;
            }
            end += p + c.len_utf8();
        }
        if start == end {
            return;
        }
        self.anchor = Some(Caret {
            block: idx,
            byte: start,
        });
        self.caret = Caret {
            block: idx,
            byte: end,
        };
    }

    /// `Ctrl+L`：选中当前这一行（源码模式按 `\n` 切，渲染模式一块就是一行）。
    pub fn select_line(&mut self) {
        let idx = self.caret.block;
        let Some(blk) = self.doc.blocks.get(idx) else {
            return;
        };
        let text = &blk.text;
        let at = self.caret.byte.min(text.len());
        let start = if self.source_mode {
            text[..at].rfind('\n').map(|i| i + 1).unwrap_or(0)
        } else {
            0
        };
        let end = if self.source_mode {
            text[at..].find('\n').map(|i| at + i).unwrap_or(text.len())
        } else {
            text.len()
        };
        self.anchor = Some(Caret {
            block: idx,
            byte: start,
        });
        self.caret = Caret {
            block: idx,
            byte: end,
        };
    }

    /// `Ctrl+E`：选中光标处的样式区间（同一段加粗/斜体/代码连成一圈）。
    pub fn select_style_range(&mut self) {
        let idx = self.caret.block;
        let Some(blk) = self.doc.blocks.get(idx) else {
            return;
        };
        let at = self.caret.byte.min(blk.text.len());
        let probe = if at == 0 {
            0
        } else {
            offsets::cluster_step_left(&blk.text, at, 1)
        };
        let style = blk.style_at(probe);
        let mut acc = 0usize;
        let (mut start, mut end) = (probe, probe);
        for r in &blk.runs {
            let s = acc;
            let e = acc + r.len;
            acc = e;
            if r.style == style && s <= probe && probe < e {
                start = s;
                end = e;
                break;
            }
        }
        if start == end {
            return;
        }
        self.anchor = Some(Caret {
            block: idx,
            byte: start,
        });
        self.caret = Caret {
            block: idx,
            byte: end,
        };
    }

    /// `Ctrl+Alt+P`：选中整段（含空段落，方便整段替换）。
    pub fn select_paragraph(&mut self) {
        let idx = self.caret.block;
        let Some(blk) = self.doc.blocks.get(idx) else {
            return;
        };
        let len = blk.text.len();
        self.anchor = Some(Caret {
            block: idx,
            byte: 0,
        });
        self.caret = Caret {
            block: idx,
            byte: len,
        };
    }

    /// `Alt+↑/↓`：把当前块（或选中的几块）整体上移/下移一行，光标跟着走。
    pub fn move_block(&mut self, dir: i32) {
        if self.read_only {
            return;
        }
        let (a, b) = self.selection_range().unwrap_or((self.caret, self.caret));
        let (start, end) = (a.block, b.block);
        // 空块是段落之间的空行：移动时跳过它们，只跟「有字的那一段」换位置，
        // 空行留在原位，视觉上就是整段上移/下移一格
        let next_text_block = |from: usize, down: bool| -> Option<usize> {
            if down {
                ((from + 1)..self.doc.blocks.len()).find(|i| !self.doc.blocks[*i].text.is_empty())
            } else {
                (0..from)
                    .rev()
                    .find(|i| !self.doc.blocks[*i].text.is_empty())
            }
        };
        let Some(j) = next_text_block(if dir < 0 { start } else { end }, dir > 0) else {
            return;
        };
        let (win_start, win_end) = if dir < 0 { (j, end) } else { (start, j) };
        let before: Vec<Block> = self.doc.blocks[win_start..=win_end].to_vec();
        let caret_before = self.caret;
        let moved: Vec<Block> = self.doc.blocks[start..=end].to_vec();
        let between: Vec<Block> = if dir < 0 {
            self.doc.blocks[j + 1..start].to_vec()
        } else {
            self.doc.blocks[end + 1..j].to_vec()
        };
        let neighbour = self.doc.blocks[j].clone();
        let mut rebuilt: Vec<Block> = Vec::with_capacity(moved.len() + between.len() + 1);
        if dir < 0 {
            // 上移：本段占掉上一段的位置，上一段落到本段原来的位置
            rebuilt.extend(moved.iter().cloned());
            rebuilt.extend(between);
            rebuilt.push(neighbour);
        } else {
            // 下移：反过来
            rebuilt.push(neighbour);
            rebuilt.extend(between);
            rebuilt.extend(moved);
        }
        for (k, blk) in rebuilt.into_iter().enumerate() {
            self.doc.blocks[win_start + k] = blk;
        }
        self.layout.sync_len(self.doc.blocks.len());
        let delta = if dir < 0 {
            -((start - j) as i32)
        } else {
            (j - end) as i32
        };
        self.caret.block = (self.caret.block as i32 + delta).max(0) as usize;
        if let Some(an) = self.anchor.as_mut() {
            an.block = (an.block as i32 + delta).max(0) as usize;
        }
        let before_len = before.len();
        self.push_undo(Undo::Structure {
            start: win_start,
            before,
            count: before_len,
            caret: caret_before,
        });
        for i in win_start..=win_end {
            self.touch(i);
        }
        self.reveal_caret();
    }

    /// 在 `idx` 之前插一个空段落，光标落进去（左侧「+」入口用）。
    pub fn insert_para_before(&mut self, idx: usize) {
        if self.read_only {
            return;
        }
        let idx = idx.min(self.doc.blocks.len());
        let caret_before = self.caret;
        let id = self.doc.alloc_id();
        self.doc
            .blocks
            .insert(idx, Block::new(id, BlockKind::Paragraph, ""));
        self.layout.sync_len(self.doc.blocks.len());
        self.caret = Caret {
            block: idx,
            byte: 0,
        };
        self.anchor = None;
        self.push_undo(Undo::Structure {
            start: idx,
            before: Vec::new(),
            count: 1,
            caret: caret_before,
        });
        self.touch(idx);
        self.reveal_caret();
    }

    /// 上移 / 下移「本节」：节 = 光标所在标题（光标在正文里就取它上方最近的标题）
    /// 起到下一个同级或更高级标题之前；整个节与相邻的同级节交换。
    pub fn move_section(&mut self, dir: i32) -> bool {
        if self.read_only {
            return false;
        }
        let blocks = &self.doc.blocks;
        let level = |i: usize| match blocks.get(i).map(|b| &b.kind) {
            Some(BlockKind::Heading(l)) => Some(*l),
            _ => None,
        };
        let Some(start) = (0..=self.caret.block.min(blocks.len().saturating_sub(1)))
            .rev()
            .find(|i| level(*i).is_some())
        else {
            return false;
        };
        let lvl = level(start).unwrap_or(1);
        let end = ((start + 1)..blocks.len())
            .find(|i| level(*i).is_some_and(|l| l <= lvl))
            .unwrap_or(blocks.len());
        let caret_before = self.caret;
        // 本节与相邻同级节在整段里的新顺序；找不到同级节就不动
        let (win_start, win_end, rebuilt): (usize, usize, Vec<Block>) = if dir < 0 {
            let Some(prev) = (0..start).rev().find(|i| level(*i) == Some(lvl)) else {
                return false;
            };
            let mut v: Vec<Block> = self.doc.blocks[start..end].to_vec();
            v.extend(self.doc.blocks[prev..start].to_vec());
            (prev, end, v)
        } else {
            let Some(next) = (end..blocks.len()).find(|i| level(*i) == Some(lvl)) else {
                return false;
            };
            let next_end = ((next + 1)..blocks.len())
                .find(|i| level(*i).is_some_and(|l| l <= lvl))
                .unwrap_or(blocks.len());
            let mut v: Vec<Block> = self.doc.blocks[next..next_end].to_vec();
            v.extend(self.doc.blocks[start..end].to_vec());
            (start, next_end, v)
        };
        let before: Vec<Block> = self.doc.blocks[win_start..win_end].to_vec();
        let bin = rebuilt.len();
        for (k, blk) in rebuilt.into_iter().enumerate() {
            self.doc.blocks[win_start + k] = blk;
        }
        self.layout.sync_len(self.doc.blocks.len());
        // 光标跟着本节走：落在新起点 + 原块在本节内的偏移
        if (start..end).contains(&caret_before.block) {
            let offset = caret_before.block - start;
            self.caret.block = win_start
                + if dir < 0 {
                    offset + (end - start)
                } else {
                    bin - (end - start) + offset
                };
        }
        self.anchor = None;
        self.push_undo(Undo::Structure {
            start: win_start,
            before,
            count: bin,
            caret: caret_before,
        });
        for i in win_start..win_end {
            self.touch(i);
        }
        self.reveal_caret();
        true
    }

    fn kind_switchable(blk: &Block) -> bool {
        !matches!(
            blk.kind,
            BlockKind::CodeFence(_)
                | BlockKind::Math
                | BlockKind::Table
                | BlockKind::Image
                | BlockKind::ThematicBreak
                | BlockKind::Raw
                | BlockKind::LinkDef
                | BlockKind::FootnoteDef
        )
    }

    /// `Ctrl+1..6` / `Ctrl+0`：把选中的段改成 N 级标题 / 普通段落。
    pub fn set_heading(&mut self, level: Option<u8>) {
        if self.read_only {
            return;
        }
        let (a, b) = self.selection_range().unwrap_or((self.caret, self.caret));
        let (s, e) = (
            a.block,
            b.block.min(self.doc.blocks.len().saturating_sub(1)),
        );
        let before: Vec<Block> = self.doc.blocks[s..=e].to_vec();
        let mut changed = false;
        for blk in &mut self.doc.blocks[s..=e] {
            if !Editor::kind_switchable(blk) {
                continue;
            }
            let new = match level {
                Some(n) => BlockKind::Heading(n.clamp(1, 6)),
                None => {
                    if matches!(blk.kind, BlockKind::Heading(_)) {
                        BlockKind::Paragraph
                    } else {
                        continue;
                    }
                }
            };
            if blk.kind != new {
                blk.kind = new;
                changed = true;
            }
        }
        if !changed {
            return;
        }
        let before_len = before.len();
        self.push_undo(Undo::Structure {
            start: s,
            before,
            count: before_len,
            caret: self.caret,
        });
        for i in s..=e {
            self.touch(i);
        }
    }

    /// 块级格式（引用 / 列表）：选中的块整体换过去，已经是这类就回正文。
    pub fn set_kind(&mut self, kind: BlockKind) {
        if self.read_only {
            return;
        }
        let (a, b) = self.selection_range().unwrap_or((self.caret, self.caret));
        let (s, e) = (
            a.block,
            b.block.min(self.doc.blocks.len().saturating_sub(1)),
        );
        let same = |k: BlockKind| std::mem::discriminant(&k) == std::mem::discriminant(&kind);
        let kind = if self.doc.blocks[s..=e]
            .iter()
            .filter(|b| Editor::kind_switchable(b))
            .all(|b| same(b.kind))
        {
            BlockKind::Paragraph
        } else {
            kind
        };
        let before: Vec<Block> = self.doc.blocks[s..=e].to_vec();
        let mut changed = false;
        let mut n = 0u64;
        for blk in &mut self.doc.blocks[s..=e] {
            if !Editor::kind_switchable(blk) {
                continue;
            }
            let new = match kind {
                BlockKind::Ordered(_) => {
                    n += 1;
                    BlockKind::Ordered(n)
                }
                k => k,
            };
            if blk.kind != new {
                blk.kind = new;
                changed = true;
            }
        }
        if !changed {
            return;
        }
        let count = before.len();
        self.push_undo(Undo::Structure {
            start: s,
            before,
            count,
            caret: self.caret,
        });
        for i in s..=e {
            self.touch(i);
        }
    }

    /// 光标块之后插一个空代码块 / 一条分隔线。
    pub fn insert_code_block(&mut self) {
        if self.read_only {
            return;
        }
        self.insert_block_after(BlockKind::CodeFence(None), "");
    }

    pub fn insert_divider(&mut self) {
        if self.read_only {
            return;
        }
        self.insert_block_after(BlockKind::ThematicBreak, "");
    }

    /// `Ctrl+=` / `Ctrl+-`：标题升降一级（普通段落按 1 级起）。
    pub fn shift_heading(&mut self, delta: i32) {
        if self.read_only {
            return;
        }
        let level = match self.doc.blocks.get(self.caret.block).map(|b| b.kind) {
            Some(BlockKind::Heading(n)) => (n as i32 + delta).clamp(1, 6) as u8,
            Some(_) if delta > 0 => 1,
            Some(_) => return,
            None => return,
        };
        self.set_heading(Some(level));
    }

    /// `Ctrl+\`：清掉选区（或当前段）的行内样式与标题级别。
    pub fn clear_style(&mut self) {
        if self.read_only {
            return;
        }
        let (a, b) = self.selection_range().unwrap_or((self.caret, self.caret));
        let (s, e) = (
            a.block,
            b.block.min(self.doc.blocks.len().saturating_sub(1)),
        );
        let before: Vec<Block> = self.doc.blocks[s..=e].to_vec();
        let mut changed = false;
        for blk in &mut self.doc.blocks[s..=e] {
            if matches!(blk.kind, BlockKind::Heading(_)) {
                blk.kind = BlockKind::Paragraph;
                changed = true;
            }
            if Editor::kind_switchable(blk) && blk.runs.iter().any(|r| r.style != Style::PLAIN) {
                let len = blk.text.len();
                blk.runs = if len == 0 {
                    Vec::new()
                } else {
                    vec![crate::model::Run {
                        len,
                        style: Style::PLAIN,
                    }]
                };
                changed = true;
            }
            if changed {
                blk.source = None;
            }
        }
        if !changed {
            return;
        }
        let before_len = before.len();
        self.push_undo(Undo::Structure {
            start: s,
            before,
            count: before_len,
            caret: self.caret,
        });
        for i in s..=e {
            self.touch(i);
        }
    }

    /// 用前后缀包住选区（同块才包；跨块不动，避免造出半个标记）。
    pub fn wrap_with(&mut self, head: &str, tail: &str) -> bool {
        if self.read_only {
            return false;
        }
        let (a, b) = self.selection_range().unwrap_or((self.caret, self.caret));
        if a.block != b.block {
            return false;
        }
        let idx = a.block;
        let Some(blk) = self.doc.blocks.get(idx) else {
            return false;
        };
        let inner = blk.text[a.byte.min(blk.text.len())..b.byte.min(blk.text.len())].to_string();
        let with = format!("{head}{inner}{tail}");
        if !self.replace_range(idx, a.byte, b.byte, &with) {
            return false;
        }
        let start = a.byte + head.len();
        self.anchor = Some(Caret {
            block: idx,
            byte: start,
        });
        self.caret = Caret {
            block: idx,
            byte: start + inner.len(),
        };
        true
    }

    /// `Ctrl+K`：把选区包成 `[文字](url)`，并把 `url` 选中，直接打字就替换。
    pub fn link_selection(&mut self) -> bool {
        if self.read_only {
            return false;
        }
        let (a, b) = self.selection_range().unwrap_or((self.caret, self.caret));
        if a.block != b.block {
            return false;
        }
        let idx = a.block;
        let Some(blk) = self.doc.blocks.get(idx) else {
            return false;
        };
        let inner = blk.text[a.byte.min(blk.text.len())..b.byte.min(blk.text.len())].to_string();
        let with = format!("[{inner}](url)");
        if !self.replace_range(idx, a.byte, b.byte, &with) {
            return false;
        }
        let url = a.byte + 1 + inner.len() + 2;
        self.anchor = Some(Caret {
            block: idx,
            byte: url,
        });
        self.caret = Caret {
            block: idx,
            byte: url + 3,
        };
        true
    }

    /// 自动配对：括号、引号成对补全。
    ///
    /// 只在渲染模式、没在输入法组合态、光标与选区同块时生效——这三条各自都能
    /// 把中文输入打乱，所以宁可少配也不误配。返回 `true` 表示这次按键已被消化。
    pub fn typed(&mut self, s: &str) -> bool {
        if self.read_only {
            return false;
        }
        if self.source_mode || self.composition.is_some() || s.chars().count() != 1 {
            return false;
        }
        let Some(ch) = s.chars().next() else {
            return false;
        };
        // 左符 → 右符。引号左右同形，靠「下一个字符是不是同一个」判跳过。
        let pair = match ch {
            '(' => Some(')'),
            '[' => Some(']'),
            '{' => Some('}'),
            '（' => Some('）'),
            '「' => Some('」'),
            '『' => Some('』'),
            '“' => Some('”'),
            '‘' => Some('’'),
            '"' => Some('"'),
            '\'' => Some('\''),
            '`' => Some('`'),
            _ => None,
        };
        let idx = self.caret.block;
        let Some(blk) = self.doc.blocks.get(idx) else {
            return false;
        };
        let text = blk.text.clone();
        let at = self.caret.byte.min(text.len());
        // 光标正停在「该配的右符」前面：只把光标挪过去，不再补一个
        if let Some((_, c)) = text[at..].char_indices().next() {
            let closes = [')', ']', '}', '）', '」', '』', '”', '’', '"', '\'', '`'];
            if closes.contains(&c) && (pair == Some(c) || ch == c) {
                self.caret = Caret {
                    block: idx,
                    byte: at + c.len_utf8(),
                };
                self.anchor = None;
                return true;
            }
        }
        let Some(close) = pair else {
            return false;
        };
        // ASCII 引号贴着字母/数字时不成对：不然 `don't` 会写成 `don''t`、
        // 光标还卡在中间。中文全角引号（“”‘’「」）任何时候都成对。
        if (ch == '\'' || ch == '"') && at > 0 {
            if let Some((_, prev)) = text[..at].char_indices().next_back() {
                if prev.is_alphanumeric() {
                    return false;
                }
            }
        }
        // 有选区就包起来，选中的内容留在中间
        if self.selection_range().is_some() {
            if self.sliced_sel_same_block() {
                let head = ch.to_string();
                let tail = close.to_string();
                return self.wrap_with(&head, &tail);
            }
            return false;
        }
        let pair_text = format!("{ch}{close}");
        self.insert_text(&pair_text);
        self.caret.byte -= close.len_utf8();
        self.anchor = None;
        true
    }

    fn sliced_sel_same_block(&self) -> bool {
        matches!(self.selection_range(), Some((a, b)) if a.block == b.block)
    }

    /// Smart Tab（Typora 口径）：光标正好在一对定界符中间时，Tab 是「跳出配对」，
    /// 不是缩进。返回 `true` 表示这次 Tab 已被消化，调用方不要再缩进。
    ///
    /// 只看紧邻的左右字符，不做整行配对推导——`*` 出现在乘号、下划线出现在
    /// 标识符里时误跳一次也没关系，比「按 Tab 却多插了四个空格」更容易撤回。
    pub fn smart_tab(&mut self) -> bool {
        if self.read_only {
            return false;
        }
        if self.selection_range().is_some() {
            return false;
        }
        let Some(jump) = self.pair_jump() else {
            return false;
        };
        let idx = self.caret.block;
        self.caret.byte = jump;
        self.anchor = None;
        self.touch(idx);
        true
    }

    /// 光标右边紧跟着闭合符、且同一块里在它前面能找到对应开符时，返回闭合之后的位置。
    ///
    /// 只认括号类：`**`、`` ` ``、`$` 在渲染模式下已经被吃掉（块里存的是纯文本
    /// `粗体`，没有星号可跳），加进去只会白白吞掉 Tab。
    fn pair_jump(&self) -> Option<usize> {
        let b = self.doc.blocks.get(self.caret.block)?;
        if matches!(b.kind, BlockKind::CodeFence(_)) {
            return None;
        }
        let mut pos = self.caret.byte.min(b.text.len());
        while !b.text.is_char_boundary(pos) {
            pos -= 1;
        }
        let left = &b.text[..pos];
        let right = &b.text[pos..];
        for (open, close) in [
            ("(", ")"),
            ("（", "）"),
            ("[", "]"),
            ("「", "」"),
            ("{", "}"),
            ("“", "”"),
            ("‘", "’"),
            ("\"", "\""),
            ("'", "'"),
        ] {
            // 左侧开符多于闭合符才算「还没闭上」：纯计数，不做整块配对推导
            let unclosed = left.matches(open).count() > left.matches(close).count();
            if right.starts_with(close) && unclosed {
                return Some(pos + close.len());
            }
        }
        None
    }

    /// 退格删空的一对括号/引号：`(|)` 一次删掉两个。
    pub fn pair_backspace(&mut self) -> bool {
        if self.read_only {
            return false;
        }
        if self.source_mode || self.selection_range().is_some() {
            return false;
        }
        let idx = self.caret.block;
        let Some(blk) = self.doc.blocks.get(idx) else {
            return false;
        };
        let text = blk.text.clone();
        let at = self.caret.byte;
        if at == 0 || at >= text.len() {
            return false;
        }
        let left = offsets::cluster_step_left(&text, at, 1);
        let right = offsets::cluster_step_right(&text, at, 1);
        let l = text[left..at].chars().next();
        let r = text[at..right].chars().next();
        let empty_pair = matches!(
            (l, r),
            (Some('('), Some(')'))
                | (Some('['), Some(']'))
                | (Some('{'), Some('}'))
                | (Some('（'), Some('）'))
                | (Some('「'), Some('」'))
                | (Some('『'), Some('』'))
                | (Some('“'), Some('”'))
                | (Some('‘'), Some('’'))
                | (Some('"'), Some('"'))
                | (Some('\''), Some('\''))
                | (Some('`'), Some('`'))
        );
        if !empty_pair {
            return false;
        }
        let start = left;
        let end = right;
        let before = self.doc.blocks[idx].clone();
        let block = &mut self.doc.blocks[idx];
        block.text.replace_range(start..end, "");
        block.shift_inline_after_remove(start, end);
        let mut runs = block.slice_runs(0, start);
        runs.extend(block.slice_runs(end, before.text.len()));
        block.runs = runs;
        block.normalize_runs();
        self.caret = Caret {
            block: idx,
            byte: start,
        };
        self.push_undo(Undo::Text {
            idx,
            before,
            caret: Caret {
                block: idx,
                byte: end,
            },
        });
        self.touch(idx);
        true
    }
}

/// 把字节下标夹到 `s` 的合法字符边界内（越界取末尾）
fn snap_at(s: &str, mut i: usize) -> usize {
    i = i.min(s.len());
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

/// 把块内 `[from, to)` 的样式改成 `style`，区间外的 runs 原样保留。
fn restyle_range(block: &mut Block, from: usize, to: usize, style: Style) {
    if to <= from {
        return;
    }
    let mut runs = Vec::with_capacity(block.runs.len() + 2);
    let mut pos = 0usize;
    for r in block.runs.drain(..) {
        let r_end = pos + r.len;
        let o_start = pos.max(from);
        let o_end = r_end.min(to);
        if o_start > pos {
            runs.push(crate::model::Run {
                len: o_start - pos,
                style: r.style,
            });
        }
        if o_end > o_start {
            runs.push(crate::model::Run {
                len: o_end - o_start,
                style,
            });
        }
        if r_end > o_end {
            runs.push(crate::model::Run {
                len: r_end - o_end,
                style: r.style,
            });
        }
        pos = r_end;
    }
    runs.retain(|r| r.len > 0);
    block.runs = runs;
}
#[cfg(test)]
mod tests {
    use super::*;

    // ===== 0.5.0 数据安全修复的回归（fuzz_edit 抓出的三类缺陷）=====

    /// 脚注引用是旁表：0.5.0 之前插入/删除文本不挪 footnotes，序列化时
    /// `[^标签]` 落在旧字节位，标记与正文错位。修复后 `shift_inline_after_*`
    /// 统一接管 images / inline_math / links / footnotes 四张表。
    #[test]
    fn footnote_refs_follow_edits_around_them() {
        let src = "正文[^1]和结尾\n\n[^1]: 注\n";
        let mut e = Editor::from_markdown(src);
        e.set_caret(0, 0);
        e.insert_text("前缀");
        let out = e.markdown();
        assert!(
            out.contains("前缀正文[^1]和结尾"),
            "插入后脚注标记应跟着正文右移：{out}"
        );
        // 删掉脚注前面的字：引用整体左移，标记仍贴回原位
        e.set_caret(0, 0);
        e.backspace();
        e.backspace();
        let out = e.markdown();
        assert!(out.contains("文[^1]和结尾"), "删除后标记应左移：{out}");
    }

    /// 撤销 / 合并块之后光标可能停在旧字节位（超出文本长度）。
    /// 修复前下一次插入直接越界 panic；修复后 `heal_caret_block` 先夹回字符边界。
    #[test]
    fn out_of_range_caret_heals_instead_of_panicking() {
        let mut e = Editor::from_markdown("ab\n");
        e.set_caret(0, 10); // 模拟撤销后残留的越界光标（set_caret 不夹取字节）
        e.insert_text("X"); // 修复前：insert_str 越界 panic
        assert_eq!(e.doc.blocks[0].text, "abX");
        e.backspace();
        assert_eq!(e.doc.blocks[0].text, "ab");
    }

    /// 旧版本写出的脏数据（runs 边界落在多字节字符中间）不许让序列化崩掉：
    /// 修复前 `text[p..].chars().unwrap()` 在非边界字节 panic；修复后跳过坏字节继续写。
    #[test]
    fn serialize_survives_runs_pointing_mid_char() {
        let src = "中文链接尾\n";
        let mut e = Editor::from_markdown(src);
        {
            let b = &mut e.doc.blocks[0];
            b.touch(); // 强制走模型序列化，而不是原样吐 source
            b.runs = vec![
                crate::model::Run {
                    len: 1,
                    style: crate::model::Style::default(),
                },
                crate::model::Run {
                    len: 14,
                    style: crate::model::Style::default(),
                },
            ];
        }
        let out = e.markdown(); // 修复前：text[1..] 非边界切片 panic
        for ch in "中文链接尾".chars() {
            assert!(out.contains(ch), "每个字都得活下来，缺了 {ch}：{out}");
        }
    }

    /// 正文里的字面反引号必须能原样活过「保存 → 重开」：序列化转义成 `` \` ``，
    /// 解析侧还原。修复前 `` \`x\` `` 重析被当成 code span，反引号凭空消失；
    /// code span 里打 ` 会与标记叠出 ```` ``` ````，行首凑够三个整段被吞进代码块。
    #[test]
    fn literal_backticks_survive_save_and_reopen() {
        let src = "前`码`后\n\n正文里的反引号\n";
        let mut e = Editor::from_markdown(src);
        // 在 code span 内（码 后面）插入字面 `` \`x\` ``：旧路径会叠出 ``` 开头的行
        e.set_caret(0, 7);
        e.insert_text("`x`");
        let t1 = e.markdown();
        let t2 = Editor::from_markdown(&t1).markdown();
        let t3 = Editor::from_markdown(&t2).markdown();
        assert_eq!(t1, t2, "一次往返不许变：{t1:?} → {t2:?}");
        assert_eq!(t2, t3, "二次往返不许变");
        // 反引号字符都还在
        for (name, t) in [("t1", &t1), ("t2", &t2)] {
            assert!(t.matches('`').count() >= 2, "{name} 反引号丢了：{t:?}");
        }
    }

    #[test]
    fn read_only_refuses_every_edit_but_keeps_the_caret_moving() {
        let src = "# 标题\n\n正文一段\n\n- 列表\n";
        let mut e = Editor::from_markdown(src);
        e.read_only = true;
        let before = e.markdown();
        e.set_caret(1, 0);
        e.insert_text("加");
        e.backspace();
        e.enter();
        e.paste_lines("粘贴\n");
        e.indent();
        e.outdent();
        e.toggle_style(|s| Style { bold: true, ..s });
        e.set_heading(Some(2));
        e.insert_code_block();
        e.insert_divider();
        e.insert_table(2);
        e.move_block(1);
        e.move_section(1);
        e.undo();
        e.redo();
        e.table_edit(TableOp::RowBelow);
        assert_eq!(e.markdown(), before);
        assert_eq!(e.revision, 0, "拒掉的编辑不该动 revision");
        // 光标与选择照常可用
        e.set_caret(2, 3);
        e.move_right(true);
        assert!(e.anchor.is_some());
    }
    #[test]
    fn move_section_swaps_with_neighbour_of_same_level() {
        let mut e =
            Editor::from_markdown("# 一\n甲\n\n## 一甲\n甲文\n\n## 一乙\n乙文\n\n# 二\n二文\n");
        // 光标放在「一乙」节里，整节上移应跨过「一甲」
        let i = e
            .doc
            .blocks
            .iter()
            .position(|b| b.text == "一乙")
            .expect("找到一乙");
        e.set_caret(i, 0);
        assert!(e.move_section(-1));
        let words: Vec<&str> = e.doc.blocks.iter().map(|b| b.text.as_str()).collect();
        let a = words.iter().position(|w| *w == "一甲").unwrap();
        let b = words.iter().position(|w| *w == "一乙").unwrap();
        assert!(b < a, "一乙 应排在 一甲 之前：{words:?}");
        // 顶层节之间也能换
        e.set_caret(0, 0);
        assert!(!e.move_section(-1), "第一个节没有上一节");
        // 顶层节之间也能换：「一」节下移，整段落到「二」后面
        assert!(e.move_section(1));
        let words: Vec<&str> = e.doc.blocks.iter().map(|b| b.text.as_str()).collect();
        assert_eq!(words.first().copied(), Some("二"), "{words:?}");
    }

    #[test]
    fn ctrl_d_piles_up_occurrences_and_types_into_all_of_them() {
        let mut e = Editor::from_markdown("foo bar foo baz foo end\n");
        e.set_caret(0, 0);
        e.select_word();
        e.select_next_occurrence();
        e.select_next_occurrence();
        assert_eq!(e.all_ranges().len(), 3, "三处同词都要进多选区");
        e.insert_text("qux");
        assert_eq!(e.doc.blocks[0].text, "qux bar qux baz qux end");
        // 整批只算一次撤销
        e.undo();
        assert_eq!(e.doc.blocks[0].text, "foo bar foo baz foo end");
    }

    #[test]
    fn extra_caret_deletes_at_every_cursor() {
        let mut e = Editor::from_markdown("abc\n\ndefg\n");
        e.set_caret(0, 3);
        e.add_caret(2, 3);
        assert_eq!(e.all_ranges().len(), 2);
        e.backspace();
        let words: Vec<&str> = e.doc.blocks.iter().map(|b| b.text.as_str()).collect();
        assert_eq!(words, ["ab", "", "deg"]);
        // 普通点击回到单光标
        e.set_caret(0, 0);
        assert_eq!(e.all_ranges().len(), 1);
    }

    #[test]
    fn idle_settle_renders_in_place_and_keeps_the_caret_on_its_char() {
        // 打完 `**加粗**` 停手（不换块）：星号收走，光标还停在同一处
        let mut e = Editor::from_markdown("前缀\n\n后段\n");
        e.set_caret(0, 6);
        e.insert_text("**加粗**");
        assert_eq!(e.caret.byte, 6 + "**加粗**".len());
        // 把「上次按键」的时间拨回过去，模拟停手
        e.last_edit = e.last_edit.map(|(i, b, _)| {
            (
                i,
                b,
                std::time::Instant::now() - std::time::Duration::from_secs(1),
            )
        });
        e.settle_idle(std::time::Duration::from_millis(400));
        let b = &e.doc.blocks[0];
        assert_eq!(b.text, "前缀加粗");
        assert!(b.runs.iter().any(|r| r.style.bold));
        // 光标落在「加粗」之后 = 前缀(6) + 加粗(6)
        assert_eq!(e.caret.byte, 12);
    }

    #[test]
    fn zero_delay_settle_reveals_on_the_editing_version() {
        // 同帧揭示：不拨时间，编辑完立刻就能收标记
        let mut e = Editor::from_markdown("前缀\n\n后段\n");
        e.set_caret(0, 6);
        e.insert_text("**加粗**");
        e.settle_idle(std::time::Duration::ZERO);
        let b = &e.doc.blocks[0];
        assert_eq!(b.text, "前缀加粗");
        assert_eq!(e.caret.byte, 12);
    }

    #[test]
    fn caret_remap_walks_markers_out_of_the_way() {
        assert_eq!(remap_caret("a**b**c", "abc", 0), Some(0));
        assert_eq!(remap_caret("a**b**c", "abc", 3), Some(1)); // 在 b 前面
        assert_eq!(remap_caret("a**b**c", "abc", 4), Some(2)); // 在 b 后面
        assert_eq!(remap_caret("a**b**c", "abc", 7), Some(3)); // 行尾
        assert_eq!(remap_caret("中文", "中文", 3), Some(3));
        // 对不齐就放弃，别猜
        assert_eq!(remap_caret("a", "b", 1), None);
    }

    #[test]
    fn leaving_a_block_renders_the_markup_typed_into_it() {
        // 打完 `**粗体**` 就换块：星号要被收进标记，文字变成真加粗
        let mut e = Editor::from_markdown("第一段\n\n第二段\n");
        e.set_caret(0, 9);
        e.insert_text("**加粗**");
        e.settle_active(); // 上一帧：光标停在这一块
        e.set_caret(1, 0);
        e.settle_active();
        let b = &e.doc.blocks[0];
        assert_eq!(b.text, "第一段加粗");
        assert!(b.runs.iter().any(|r| r.style.bold));
        // 写回磁盘时标记要回来，一个字都不能丢
        assert!(e.markdown().contains("**加粗**"));
    }

    #[test]
    fn a_typed_prefix_promotes_the_paragraph_kind() {
        let mut e = Editor::from_markdown("标题\n\n正文\n");
        e.set_caret(0, 0);
        e.insert_text("## ");
        e.settle_active();
        e.set_caret(1, 0);
        e.settle_active();
        assert_eq!(e.doc.blocks[0].kind, BlockKind::Heading(2));
        assert_eq!(e.doc.blocks[0].text, "标题");

        // 列表同理
        e.set_caret(1, 0);
        e.insert_text("- 条目");
        e.settle_active();
        e.set_caret(0, 0);
        e.settle_active();
        assert!(matches!(e.doc.blocks[1].kind, BlockKind::Bullet));
        assert_eq!(e.doc.blocks[1].text, "条目");
    }

    #[test]
    fn settling_keeps_untouched_blocks_byte_identical() {
        // 没编辑过的块 `source` 还在，定稿不能改写它的原文（缩进、`*` 还是 `-`）
        let mut e = Editor::from_markdown("* 用星号\n\n   缩进两格\n");
        let before: Vec<Option<String>> = e.doc.blocks.iter().map(|b| b.source.clone()).collect();
        e.set_caret(0, 1);
        e.set_caret(1, 1);
        e.settle_active();
        let after: Vec<Option<String>> = e.doc.blocks.iter().map(|b| b.source.clone()).collect();
        assert_eq!(before, after);
    }
    #[test]
    fn source_enter_continues_list_and_quote() {
        use super::source_continue_prefix as p;
        assert_eq!(p("- 项目"), "- ");
        assert_eq!(p("  - 缩进项"), "  - ");
        assert_eq!(p("3. 第三"), "4. ");
        assert_eq!(p("> 引用"), "> ");
        assert_eq!(p("> > 两层"), "> > ");
        assert_eq!(p("- [x] 做完了"), "- [ ] ");
        assert_eq!(p("普通一行"), "");
        // 空条目 = 退出这一层
        assert_eq!(p("- "), "");
        assert_eq!(p("> "), "");
        assert_eq!(p("一"), "");
    }

    #[test]
    fn source_enter_inserts_prefix_and_keeps_text() {
        let mut e = Editor::from_source("- a\n- b\n");
        // 光标放到第一行末尾
        e.set_caret(0, 3);
        e.enter();
        assert_eq!(e.source_text(), "- a\n- \n- b\n");
        assert_eq!(e.caret.byte, 6);
    }
    use crate::model::Lang;

    /// 解析时行首缩进要落到块的 `indent` 上（排版和符号绘制都靠它）
    #[test]
    fn parsed_indent_lands_on_the_block() {
        let e = Editor::from_markdown("- a\n  - b\n    - c\n");
        let levels: Vec<u8> = e.doc.blocks.iter().map(|b| b.indent).collect();
        assert_eq!(levels, vec![0, 1, 2]);
    }

    /// 行内公式：文本里落一个占位字符、源码进旁表，写回原样复原；
    /// 编辑（插入 / 删除）时占位位置跟着挪，整段被删掉就一起丢掉
    #[test]
    fn inline_math_roundtrips_and_follows_edits() {
        let mut e = Editor::from_markdown("前 $x^2$ 后\n");
        let b = &e.doc.blocks[0];
        assert_eq!(
            b.text,
            format!("前 {} 后", crate::model::OBJ_CHAR),
            "公式换成占位符"
        );
        assert_eq!(b.inline_math.len(), 1);
        assert_eq!(b.inline_math[0].1, "x^2");
        assert_eq!(e.markdown(), "前 $x^2$ 后\n", "写回按原样还原");

        // 在公式前面插字：占位位置整体右移，写回还是对的
        e.set_caret(0, 0);
        e.insert_text("啊");
        assert_eq!(
            e.doc.blocks[0].inline_math[0].0,
            "啊前 ".len(),
            "占位符跟着右移"
        );
        assert_eq!(e.markdown(), "啊前 $x^2$ 后\n");

        // 整个占位符删掉：公式表里那条也要消失，不能留成孤儿
        let pos = e.doc.blocks[0].inline_math[0].0;
        e.set_caret(0, pos);
        e.move_right(false);
        e.backspace();
        assert!(
            e.doc.blocks[0].inline_math.is_empty(),
            "字符没了映射也要清掉"
        );
        assert!(!e.markdown().contains("x^2"));
    }

    /// `$ ` 开头、`x$ ` 结尾、空内容、`$$` 都不当行内公式
    #[test]
    fn inline_math_rejects_lookalikes() {
        let e = Editor::from_markdown("价格是 $ 5 元\n");
        assert!(e.doc.blocks[0].inline_math.is_empty());
        let e = Editor::from_markdown("a $$ b\n");
        assert!(e.doc.blocks[0].inline_math.is_empty());
        let e = Editor::from_markdown("空 $ $ 公式\n");
        assert!(e.doc.blocks[0].inline_math.is_empty());
        // 反引号里的 `$` 属于代码，不解析
        let e = Editor::from_markdown("`$x$` 是代码\n");
        assert!(e.doc.blocks[0].inline_math.is_empty());
    }

    /// 列表项里的 Tab 是「降一级」：改层级、不碰文本，Shift+Tab 对称退回
    #[test]
    fn tab_nests_list_items_without_touching_text() {
        let mut e = Editor::from_markdown("- 父项\n");
        e.set_caret(0, 1);
        let text = e.doc.blocks[0].text.clone();
        e.indent();
        assert_eq!(e.doc.blocks[0].indent, 1);
        assert_eq!(e.doc.blocks[0].text, text, "文本一个字节都不该动");
        e.indent();
        assert_eq!(e.doc.blocks[0].indent, 2);
        e.outdent();
        assert_eq!(e.doc.blocks[0].indent, 1);
        // 撤销：三次层级改动各占一步，连着撤回去就回到顶格
        e.undo();
        assert_eq!(e.doc.blocks[0].indent, 2);
        e.undo();
        assert_eq!(e.doc.blocks[0].indent, 1);
        e.undo();
        assert_eq!(e.doc.blocks[0].indent, 0);
    }

    /// 正文段落没缩进时按 Tab 仍然是插空格（用户可能要写缩进代码/表格以外的排版）
    #[test]
    fn tab_still_inserts_spaces_in_plain_paragraphs() {
        let mut e = Editor::from_markdown("正文\n");
        e.set_caret(0, 0);
        e.indent();
        assert_eq!(e.doc.blocks[0].text, "    正文");
        assert_eq!(e.doc.blocks[0].indent, 0);
    }

    /// 缩进列表项末尾回车：新条目继承层级；空条目回车退出时层级归零
    #[test]
    fn enter_inherits_indent_and_escape_clears_it() {
        let mut e = Editor::from_markdown("- a\n  - b\n");
        e.set_caret(1, 1);
        e.enter();
        assert_eq!(e.doc.blocks[2].indent, 1, "新条目跟着父项缩进");
        // 空条目再回车：退出列表，缩进也一并清掉
        e.enter();
        assert_eq!(e.doc.blocks[2].kind, BlockKind::Paragraph);
        assert_eq!(e.doc.blocks[2].indent, 0);
    }

    /// 输入法组合中（拼音还没上屏）：拼音不进文档，但标记照旧占位，
    /// 这样上屏那一刻排版不会横向跳。
    #[test]
    fn composing_keeps_ghost_but_does_not_touch_text() {
        let mut e = Editor::from_markdown("**粗** 尾\n");
        e.set_caret(0, 3);
        let before = e.doc.blocks[0].text.clone();
        e.compose("zhong");
        assert_eq!(e.doc.blocks[0].text, before, "组合串不该写进文档");
        assert_eq!(e.composition.as_deref(), Some("zhong"));
        assert!(e.active_ghost().is_empty(), "旧接口在组合期间不给标记");
        assert!(
            !e.caret_ghost().is_empty(),
            "排版用的标记得留着，否则上屏瞬间整行会跳"
        );
        // 清空 = 取消组合
        e.compose("");
        assert!(e.composition.is_none());
    }

    /// 上屏：组合串插到光标处并清掉组合态。
    #[test]
    fn commit_composition_inserts_text_at_caret() {
        let mut e = Editor::from_markdown("ab\n");
        e.set_caret(0, 1);
        e.compose("中");
        e.commit_composition();
        assert_eq!(e.doc.blocks[0].text, "a中b");
        assert!(e.composition.is_none(), "上屏后不该还留着组合态");
        assert_eq!(
            e.caret,
            Caret { block: 0, byte: 4 },
            "光标应停在插入的字后面"
        );
    }

    /// 大文档打开时只排首屏，剩下的由 `warm` 补齐；补完的总高度必须和全量排版一致。
    #[test]
    fn big_document_opens_with_first_screen_only() {
        let mut src = String::new();
        for i in 0..2_500 {
            src.push_str(&format!(
                "第 {i} 段普通文字，用来测试大文档的首屏排版。\n\n"
            ));
        }
        let mut e = Editor::from_markdown(&src);
        let n = e.doc.blocks.len();
        assert!(n > LAZY_LAYOUT_BLOCKS, "样本得真能触发懒排版：{n} 块");
        assert!(e.unlaid_blocks() > 0, "打开时不该全量排");
        assert!(
            e.layout.total_height() > 0.0,
            "首屏那几块必须是排过的，否则第一帧就是空白"
        );

        let lazy_total = {
            let mut guard = 0;
            while e.warm(u64::MAX) {
                guard += 1;
                assert!(guard < 10);
            }
            assert_eq!(e.unlaid_blocks(), 0, "warm 之后不该还有块没排");
            e.layout.total_height()
        };

        let mut full = LayoutCache::new(Metrics::default());
        full.sync_len(n);
        for (i, b) in e.doc.blocks.iter().enumerate() {
            full.relayout(i, b);
        }
        assert!(
            (lazy_total - full.total_height()).abs() < 0.01,
            "补排后的总高度必须等于全量排版：{lazy_total} vs {}",
            full.total_height()
        );
    }

    #[test]
    fn typing_a_word_is_one_undo_step() {
        let mut e = Editor::from_markdown("abc\n");
        e.set_caret(0, 3);
        for c in ["x", "y", "z"] {
            e.insert_text(c);
        }
        assert_eq!(e.doc.blocks[0].text, "abcxyz");
        e.undo();
        assert_eq!(e.doc.blocks[0].text, "abc", "连打的三个字应该一步撤干净");
    }

    #[test]
    fn backspace_run_is_one_undo_step() {
        let mut e = Editor::from_markdown("abcdef\n");
        e.set_caret(0, 6);
        for _ in 0..3 {
            e.backspace();
        }
        assert_eq!(e.doc.blocks[0].text, "abc");
        e.undo();
        assert_eq!(e.doc.blocks[0].text, "abcdef", "连按退格应一步还原");
    }

    #[test]
    fn enter_in_code_fence_does_not_split_the_fence() {
        let mut e = Editor::from_markdown("```rust\nlet a = 1;\n```\n");
        assert!(matches!(e.doc.blocks[0].kind, BlockKind::CodeFence(_)));
        e.set_caret(0, e.doc.blocks[0].text.len());
        e.enter();
        assert_eq!(e.doc.blocks.len(), 1, "代码块里回车不该切出新块");
        assert!(e.doc.blocks[0].text.ends_with('\n'));
    }

    #[test]
    fn enter_after_heading_continues_as_paragraph() {
        let mut e = Editor::from_markdown("# 标题\n");
        e.set_caret(0, e.doc.blocks[0].text.len());
        e.enter();
        assert_eq!(e.doc.blocks.len(), 2);
        assert_eq!(e.doc.blocks[1].kind, BlockKind::Paragraph);
    }

    #[test]
    fn enter_in_list_continues_and_empty_item_escapes() {
        let mut e = Editor::from_markdown("- 第一项\n");
        e.set_caret(0, e.doc.blocks[0].text.len());
        e.enter();
        assert_eq!(e.doc.blocks[1].kind, BlockKind::Bullet, "回车延续列表");
        // 空条目再回车 = 退出列表
        e.enter();
        assert_eq!(e.doc.blocks[2].kind, BlockKind::Paragraph);
        // 有序列表要把编号 +1
        let mut o = Editor::from_markdown("1. 一\n");
        o.set_caret(0, o.doc.blocks[0].text.len());
        o.enter();
        assert_eq!(o.doc.blocks[1].kind, BlockKind::Ordered(2));
    }

    #[test]
    fn indent_inserts_four_spaces_at_caret() {
        let mut e = Editor::from_markdown("abc\n");
        e.set_caret(0, 3);
        e.indent();
        assert_eq!(e.doc.blocks[0].text, "abc    ");
        e.undo();
        assert_eq!(e.doc.blocks[0].text, "abc");
    }

    #[test]
    fn outdent_removes_up_to_four_leading_spaces() {
        // 直接从模型建块：走 markdown 解析的话四个空格会被当成缩进代码块
        let mut doc = Document::default();
        let id = doc.alloc_id();
        doc.blocks
            .push(Block::new(id, BlockKind::Paragraph, "    code"));
        let mut e = Editor::new(doc, Metrics::default());
        e.set_caret(0, 6);
        e.outdent();
        assert_eq!(e.doc.blocks[0].text, "code");
        e.undo();
        assert_eq!(e.doc.blocks[0].text, "    code");
    }

    #[test]
    fn table_cells_are_editable_through_the_plain_text_path() {
        // 表格块存 TSV，所以打字、Tab、回车全都走正文那一套，不需要第二套逻辑
        let mut e = Editor::from_markdown("| a | b |\n| --- | --- |\n| 1 | 2 |\n");
        assert_eq!(e.doc.blocks[0].text, "a\tb\n1\t2");
        // 在表头 "a" 后面打字
        e.set_caret(0, 1);
        e.insert_text("x");
        assert_eq!(e.doc.blocks[0].text, "ax\tb\n1\t2");
        // Tab 在表格里是「跳到下一格」
        e.set_caret(0, 0);
        assert!(e.table_tab(false));
        assert_eq!(e.caret.byte, 3);
        assert_eq!(e.doc.blocks[0].text, "ax\tb\n1\t2", "跳格不动文本");
        // 回车在表格里是新增一行
        e.set_caret(0, e.doc.blocks[0].text.len());
        e.enter();
        e.insert_text("尾巴");
        assert_eq!(e.doc.blocks.len(), 1, "回车不能把表格拆成两个块");
        assert!(e.doc.blocks[0].text.ends_with("\n尾巴"));
        // 撤销是连续输入合并的，一次敲击不等于一次撤销：一直撤到文本原样
        for _ in 0..8 {
            if e.doc.blocks[0].text == "a\tb\n1\t2" {
                break;
            }
            e.undo();
        }
        assert_eq!(e.doc.blocks[0].text, "a\tb\n1\t2");
    }

    #[test]
    fn table_tab_walks_the_grid_and_appends_a_row_at_the_end() {
        let mut e = Editor::from_markdown("| a | b |\n| --- | --- |\n| c | d |\n");
        e.set_caret(0, 0);
        let mut path = Vec::new();
        for _ in 0..4 {
            assert!(e.table_tab(false));
            path.push(e.caret.byte);
        }
        // 0 → 2 → 4 → 6 → 末格补一行，落新行首格
        assert_eq!(path, vec![2, 4, 6, 8]);
        assert_eq!(e.doc.blocks[0].text, "a\tb\nc\td\n\t");
        assert!(e.table_tab(true));
        assert_eq!(e.caret.byte, 6);
    }

    #[test]
    fn table_ops_rewrite_the_grid_and_keep_the_caret_in_place() {
        let mut e = Editor::from_markdown("| a | b |\n| --- | --- |\n| c | d |\n");
        e.set_caret(0, 0);
        assert!(e.table_edit(TableOp::ColRight));
        assert_eq!(e.doc.blocks[0].text, "a\t\tb\nc\t\td");
        assert_eq!(e.caret.byte, 2);
        assert!(e.table_edit(TableOp::RowBelow));
        assert_eq!(e.doc.blocks[0].text, "a\t\tb\n\t\t\nc\t\td");
        assert!(e.table_edit(TableOp::DeleteRow));
        assert_eq!(e.doc.blocks[0].text, "a\t\tb\nc\t\td");
        assert!(e.table_edit(TableOp::DeleteCol));
        assert_eq!(e.doc.blocks[0].text, "a\tb\nc\td");
        e.set_caret(0, 0);
        assert!(e.table_edit(TableOp::DeleteCol));
        assert_eq!(e.doc.blocks[0].text, "b\nd");
        assert!(!e.table_edit(TableOp::DeleteCol), "只剩一列时不许再删");
        // 改完是能序列化成真表格的
        assert!(e.markdown().contains("| b |"), "{}", e.markdown());
    }

    #[test]
    fn insert_table_puts_an_empty_grid_after_the_caret() {
        let mut e = Editor::from_markdown("abc\n");
        e.set_caret(0, 3);
        e.insert_table(3);
        assert_eq!(e.doc.blocks.len(), 2);
        assert_eq!(e.doc.blocks[1].kind, BlockKind::Table);
        assert_eq!(e.doc.blocks[1].text, "\t\t\n\t\t");
        assert_eq!(e.caret.block, 1);
        let md = e.markdown();
        assert!(md.contains("|  |  |  |"), "{md}");
        assert!(md.contains("| --- | --- | --- |"), "{md}");
    }

    #[test]
    fn backspace_at_table_start_does_not_merge_into_previous_block() {
        let mut e = Editor::from_markdown("前一段\n\n| a |\n| --- |\n| 1 |\n");
        let idx = e.doc.blocks.len() - 1;
        assert_eq!(e.doc.blocks[idx].kind, BlockKind::Table);
        let before = e.doc.blocks.len();
        e.set_caret(idx, 0);
        e.backspace();
        assert_eq!(e.doc.blocks.len(), before, "表格块首退格不该吞掉上一段");
        assert_eq!(e.doc.blocks[idx].text, "a\n1");
    }

    #[test]
    fn find_all_is_case_insensitive_and_covers_blocks() {
        let e = Editor::from_markdown("Rust 和 rust\n\n另一段：RUST\n");
        let hits = e.find_all("rust");
        assert_eq!(hits.len(), 3, "跨块、大小写不敏感");
        assert_eq!(hits[0].0, 0);
        assert_eq!(hits[2].0, 2);
        assert!(e.find_all("").is_empty());
        assert!(e.find_all("找不到").is_empty());
    }

    #[test]
    fn find_hits_respects_case_when_asked() {
        let e = Editor::from_markdown("Rust 和 rust\n\n另一段：RUST\n");
        assert_eq!(e.find_hits("rust", true).len(), 1);
        assert_eq!(e.find_hits("RUST", true).len(), 1);
        assert_eq!(e.find_hits("rust", false).len(), 3);
    }

    #[test]
    fn find_with_whole_word_and_regex() {
        let e = Editor::from_markdown("rust rustacean Rust\n\n另一行：rust-lang\n");
        // 全词：不吃 rustacean / rust-lang
        let whole = e.find_with(
            "rust",
            FindOpts {
                case_sensitive: false,
                whole_word: true,
                regex: false,
            },
        );
        assert_eq!(
            whole.len(),
            3,
            "rustacean 不算整词，rust-lang 的连字符算分隔：{whole:?}"
        );
        // 正则 + 组引用替换
        let mut e2 = Editor::from_markdown("版本 v1.2 和 v3.4\n");
        let n = e2.replace_all_opts(
            r"v(\d+)\.(\d+)",
            "$2.$1",
            FindOpts {
                regex: true,
                ..Default::default()
            },
        );
        assert_eq!(n, 2);
        assert_eq!(e2.markdown().trim(), "版本 2.1 和 4.3");
        // 写坏的正则：不命中，也不 panic
        assert!(
            e2.find_with(
                "([",
                FindOpts {
                    regex: true,
                    ..Default::default()
                }
            )
            .is_empty()
        );
    }

    #[test]
    fn find_all_handles_multibyte_repeats() {
        // 中文多字节：第二处命中的起点不能切在码点中间（曾 panic）
        let e = Editor::from_markdown("加粗 加粗 加粗\n");
        let hits = e.find_all("加粗");
        assert_eq!(hits.len(), 3);
        assert_eq!(hits[1].1, "加粗 ".len());
    }

    #[test]
    fn replace_all_rewrites_text_and_undoes_in_one_step() {
        let mut e = Editor::from_markdown("Rust 和 rust\n\n另一段：RUST\n");
        let n = e.replace_all("rust", "Go");
        assert_eq!(n, 3, "大小写不敏感全替");
        let md = e.markdown();
        assert!(!md.to_lowercase().contains("rust"), "全文不该残留：{md}");
        assert_eq!(md.matches("Go").count(), 3);
        // 一条撤销退回替换前
        e.undo();
        assert_eq!(e.find_all("rust").len(), 3, "撤销一次应全部回来");
        e.redo();
        assert_eq!(e.find_all("rust").len(), 0);
    }

    #[test]
    fn replace_image_url_hits_block_and_inline_images() {
        let mut e =
            Editor::from_markdown("![标题](cover.png)\n\n正文里的 ![行内](cover.png) 也换\n");
        // 图片地址根本不进正文文本（行内图只留一个 U+FFFC），所以 replace_all 一处也命不中
        assert_eq!(
            e.replace_all("cover.png", "x.png"),
            0,
            "search 看不到图片地址"
        );
        assert_eq!(
            e.replace_image_url("cover.png", "https://cdn/a.png"),
            2,
            "块图 + 行内图各一处"
        );
        let md = e.markdown();
        assert_eq!(
            md.matches("https://cdn/a.png").count(),
            2,
            "块图与行内图都换掉：{md}"
        );
        assert!(!md.contains("cover.png"), "旧地址不该残留：{md}");
        // 整篇一条撤销
        e.undo();
        assert!(
            e.markdown().contains("cover.png"),
            "撤销一次应回到原样：{}",
            e.markdown()
        );
    }

    #[test]
    fn replace_image_url_ignores_non_matching_urls() {
        let mut e = Editor::from_markdown("![a](a.png)\n");
        assert_eq!(e.replace_image_url("b.png", "https://cdn/b.png"), 0);
        assert_eq!(e.replace_image_url("a.png", "a.png"), 0, "新旧相同不算改动");
        assert!(e.markdown().contains("a.png"));
    }

    #[test]
    fn replace_all_keeps_lengths_and_styles_consistent() {
        // 替换串长短都不同：runs 必须和 text 等长，否则排版会越界 panic
        let mut e = Editor::from_markdown("加粗 加粗\n\n第三个 加粗 结尾\n");
        let n = e.replace_all("加粗", "AAA");
        assert_eq!(n, 3);
        for b in &e.doc.blocks {
            assert_eq!(
                b.runs.iter().map(|r| r.len).sum::<usize>(),
                b.text.len(),
                "runs 与文本长度必须一致"
            );
        }
        e.ensure_laid_out(0);
        assert_eq!(e.markdown(), "AAA AAA\n\n第三个 AAA 结尾\n");
        // 空串 = 删除命中
        let n = e.replace_all("AAA", "");
        assert_eq!(n, 3);
        assert_eq!(e.markdown(), " \n\n第三个  结尾\n");
    }

    #[test]
    fn replace_range_edits_one_hit() {
        let mut e = Editor::from_markdown("one two one\n");
        let hits = e.find_all("one");
        assert_eq!(hits.len(), 2);
        let (b, s, t) = hits[0];
        assert!(e.replace_range(b, s, t, "1"));
        assert_eq!(e.doc.blocks[0].text, "1 two one");
        assert_eq!(e.caret.byte, 1, "光标停在新文本之后");
        e.undo();
        assert_eq!(e.doc.blocks[0].text, "one two one");
    }

    #[test]
    fn toggle_task_flips_state_and_undoes() {
        let mut e = Editor::from_markdown("- [ ] 待办\n");
        assert_eq!(e.doc.blocks[0].kind, BlockKind::Task(false));
        e.toggle_task(0);
        assert_eq!(e.doc.blocks[0].kind, BlockKind::Task(true));
        assert_eq!(e.doc.blocks[0].text, "待办", "勾选不该动文本");
        // 勾选后序列化成 [x]
        assert!(crate::inline::serialize_block(&e.doc.blocks[0]).starts_with("- [x] "));
        e.undo();
        assert_eq!(e.doc.blocks[0].kind, BlockKind::Task(false), "撤销回未勾选");
    }

    #[test]
    fn enter_in_task_continues_unchecked_then_escapes() {
        let mut e = Editor::from_markdown("- [x] 已办\n");
        e.set_caret(0, e.doc.blocks[0].text.len());
        e.enter();
        assert_eq!(e.doc.blocks[1].kind, BlockKind::Task(false), "新条目不带勾");
        e.enter(); // 空条目再回车退出
        assert_eq!(e.doc.blocks[2].kind, BlockKind::Paragraph);
    }

    #[test]
    fn smart_home_goes_to_line_start_then_block_start() {
        let m = Metrics {
            max_width: 60.0,
            ..Metrics::default()
        }
        .with_measure(|_| 10.0);
        let mut doc = Document::default();
        let id = doc.alloc_id();
        doc.blocks.push(Block::new(
            id,
            BlockKind::Paragraph,
            "abcdefghijklmnopqrstuvwxyz",
        ));
        let mut e = Editor::new(doc, m);
        e.set_caret(0, 8); // 第二行中间
        e.move_line_start(false);
        assert_eq!(e.caret.byte, 6, "先到当前折行的行首");
        e.move_line_start(false);
        assert_eq!(e.caret.byte, 0, "再按一次到段落首");
    }

    #[test]
    fn vertical_move_keeps_the_column() {
        // 窄版心，保证每行都能折。第一行放 "abcdefg..." 这种等宽串，
        // 光标停在第一行第 4 个字符处，往下两行应该还落在同一列附近。
        let m = Metrics {
            max_width: 60.0,
            ..Metrics::default()
        }
        .with_measure(|_| 10.0);
        let mut doc = Document::default();
        let id = doc.alloc_id();
        doc.blocks.push(Block::new(
            id,
            BlockKind::Paragraph,
            "abcdefghijklmnopqrstuvwxyz",
        ));
        let mut e = Editor::new(doc, m);
        e.set_caret(0, 3);
        let l = e.layout.get(0, &e.doc.blocks[0].clone());
        assert!(l.lines.len() >= 3, "这段应该折成多行");
        let x0 = l.x_in_line(3, &e.doc.blocks[0], e.layout.metrics());

        e.move_vertical(1, false);
        let x1 = e.layout.get(0, &e.doc.blocks[0].clone()).x_in_line(
            e.caret.byte,
            &e.doc.blocks[0],
            e.layout.metrics(),
        );
        assert!(
            (x1 - x0).abs() < 0.01,
            "换行后应保持同一列：x0={x0} x1={x1}"
        );

        // 继续往下，goal_x 仍然沿用最初那一列
        e.move_vertical(1, false);
        let x2 = e.layout.get(0, &e.doc.blocks[0].clone()).x_in_line(
            e.caret.byte,
            &e.doc.blocks[0],
            e.layout.metrics(),
        );
        assert!((x2 - x0).abs() < 0.01, "连续下移不该往行尾漂");
    }

    #[test]
    fn horizontal_move_resets_the_goal_column() {
        let m = Metrics {
            max_width: 60.0,
            ..Metrics::default()
        }
        .with_measure(|_| 10.0);
        let mut doc = Document::default();
        let id = doc.alloc_id();
        doc.blocks.push(Block::new(
            id,
            BlockKind::Paragraph,
            "abcdefghijklmnopqrstuvwxyz",
        ));
        let mut e = Editor::new(doc, m);
        e.set_caret(0, 3);
        e.move_vertical(1, false);
        assert!(e.goal_x.is_some());
        e.move_right(false);
        assert!(e.goal_x.is_none(), "横向移动后目标列应清空");
    }

    #[test]
    fn shift_vertical_keeps_selection_across_blocks() {
        let mut e = Editor::from_markdown("foo bar\n\n第二段文字\n");
        e.set_caret(0, 3);
        e.move_vertical(1, true);
        let (a, h) = e.selection_range().expect("Shift+上下跨块应该有选区");
        assert_eq!(a, Caret { block: 0, byte: 3 });
        assert_ne!(a.block, h.block, "选区应该跨过块边界");
    }

    #[test]
    fn switching_fence_language_rewrites_the_fence_line() {
        // 只改 kind 不改原始围栏行的话，界面变了、存盘没变
        let mut e = Editor::from_markdown("```json\n{\"a\": 1}\n```\n");
        assert_eq!(e.doc.blocks[0].fence_info.as_deref(), Some("json"));
        e.set_fence_lang(0, Some("rust"));
        let md = e.markdown();
        assert!(md.starts_with("```rust\n"), "实际写回：{md:?}");
        assert!(md.trim_end().ends_with("```"));
        // 去掉语言
        e.set_fence_lang(0, None);
        assert!(e.markdown().starts_with("```\n"));
    }

    #[test]
    fn unknown_fence_language_is_not_lost() {
        // `sql` 在 `Lang` 里是 Other，靠 fence_info 才留得住
        let mut e = Editor::from_markdown("```sql\nselect 1;\n```\n");
        assert!(matches!(
            e.doc.blocks[0].kind,
            BlockKind::CodeFence(Some(Lang::Other))
        ));
        e.insert_text("x");
        let md = e.markdown();
        assert!(md.starts_with("```sql\n"), "实际写回：{md:?}");
    }

    #[test]
    fn edited_code_block_gets_its_closing_fence_back() {
        // 编辑过的块不再用原始源码，重新生成时必须补收尾围栏
        let mut e = Editor::from_markdown("```rust\nlet a = 1;\n```\n");
        e.set_caret(0, 0);
        e.insert_text("// hi\n");
        let md = e.markdown();
        assert_eq!(md.matches("```").count(), 2, "实际写回：{md:?}");
    }

    #[test]
    fn caret_moves_into_folded_block_unfold_it() {
        let mut e = Editor::from_markdown("```rust\nlet a = 1;\nlet b = 2;\n```\n");
        assert_eq!(e.toggle_fold(0), Some(true));
        assert!(e.is_folded(0));
        assert!(e.layout.get(0, &e.doc.blocks[0]).lines.is_empty());
        e.set_caret(0, 3);
        assert!(!e.is_folded(0), "光标走进去必须展开");
        assert!(!e.layout.get(0, &e.doc.blocks[0]).lines.is_empty());
    }

    #[test]
    fn revision_tracks_edits_for_dirty_flag() {
        let mut e = Editor::from_markdown("# 标题\n\n正文一段。\n");
        let base = e.revision;
        e.insert_text("一");
        assert!(e.revision > base, "输入后 revision 应该变化");
        let after_insert = e.revision;
        e.backspace();
        assert!(e.revision > after_insert);
        let after_backspace = e.revision;
        // 撤销同样算一次变化：内容回到原样，但「改过」这件事仍成立，
        // 视图层靠这个让 Ctrl+S 的脏标记不会在撤销后错误消失。
        e.undo();
        assert!(e.revision > after_backspace);
    }

    #[test]
    fn opening_a_document_is_not_dirty() {
        let e = Editor::from_markdown("# 标题\n\n正文。\n");
        assert_eq!(e.revision, 0);
    }

    /// 行内图片在模型里只是一个字符，位置必须跟着文本编辑走，
    /// 否则「在图片前面打字」之后保存出来的文件里会剩一个裸的 U+FFFC。
    #[test]
    fn typing_before_inline_image_keeps_it_serializable() {
        let mut e = Editor::from_markdown("前文![图](./a.png)后文\n");
        e.set_caret(0, 0);
        e.insert_text("加");
        let out = e.markdown();
        assert!(
            out.contains("![") && out.contains("./a.png"),
            "图片 URL 不能丢：{out}"
        );
        assert!(!out.contains('\u{FFFC}'), "序列化后不该残留对象字符：{out}");
        assert!(out.contains("加前文"));
    }

    #[test]
    fn enter_splits_inline_image_into_next_block() {
        let mut e = Editor::from_markdown("前文![图](./a.png)后文\n");
        e.set_caret(0, "前文".len());
        e.enter();
        assert_eq!(e.doc.blocks.len(), 2);
        let out = e.markdown();
        assert!(!out.contains('\u{FFFC}'), "切分后也不能残留对象字符：{out}");
        assert_eq!(out.matches("./a.png").count(), 1);
    }

    #[test]
    fn deleting_the_object_char_drops_the_image() {
        let mut e = Editor::from_markdown("前文![图](./a.png)后文\n");
        let pos = "前文".len();
        e.set_caret(0, pos);
        // 光标停在对象字符前，右移一格再退格 == 删掉这个字符
        e.move_right(false);
        e.backspace();
        assert!(
            e.doc.blocks[0].images.is_empty(),
            "字符没了图片映射也要清掉"
        );
        let out = e.markdown();
        assert!(!out.contains("./a.png"));
    }

    /// 链接的区间也得跟着编辑走，否则保存出来的语法会错位。
    #[test]
    fn typing_inside_link_grows_it() {
        let mut e = Editor::from_markdown("看[文档](https://x.dev)吧\n");
        // 光标放进"文档"中间：文档 的第一个字节之后
        e.set_caret(0, "看".len() + 3);
        e.insert_text("A");
        let out = e.markdown();
        assert_eq!(out.trim_end(), "看[文A档](https://x.dev)吧");
    }

    #[test]
    fn typing_before_link_shifts_it() {
        let mut e = Editor::from_markdown("看[文档](https://x.dev)吧\n");
        e.set_caret(0, 0);
        e.insert_text("先");
        assert_eq!(e.markdown().trim_end(), "先看[文档](https://x.dev)吧");
    }

    #[test]
    fn deleting_link_text_drops_the_span() {
        let mut e = Editor::from_markdown("看[文档](https://x.dev)吧\n");
        let start = "看".len();
        let end = start + "文档".len();
        // 从链接末尾往左选两个字，再退格
        e.set_caret(0, end);
        e.move_left(true);
        e.move_left(true);
        e.backspace();
        let out = e.markdown();
        assert_eq!(out.trim_end(), "看吧");
        assert!(e.doc.blocks[0].links.is_empty(), "删光了就不要再留下空链接");
    }

    #[test]
    fn enter_splits_link_into_two() {
        let mut e = Editor::from_markdown("[文档](https://x.dev)\n");
        e.set_caret(0, "文".len());
        e.enter();
        assert_eq!(e.doc.blocks.len(), 2);
        let out = e.markdown();
        // 块之间用空行分隔
        assert_eq!(out.trim_end(), "[文](https://x.dev)\n\n[档](https://x.dev)");
    }

    #[test]
    fn source_mode_roundtrips_the_original_text() {
        let src = "# 标题\n\n第一段 **加粗**\n\n```rust\nlet a = 1;\n```\n\n- 列表\n- 列表二\n";
        let mut e = Editor::from_source(src);
        assert!(e.source_mode);
        assert_eq!(e.source_text(), src, "源码模式要原样吐出原文");
        // 改两个字，写回磁盘的必须是原文而不是重新序列化的 markdown
        e.set_caret(0, 2);
        e.insert_text("新");
        assert!(e.document_text().contains("新标题"));
        assert!(
            e.document_text().starts_with("# 新标题\n\n第一段"),
            "源码模式下 document_text 不能被重新排版改写：{}",
            e.document_text()
        );
    }

    #[test]
    fn toggling_source_keeps_caret_in_place() {
        let src = "# 一\n\n甲乙丙丁\n\n> 引用\n";
        let mut e = Editor::from_markdown(src);
        // 光标落在「甲乙丙丁」的第三个字后面
        let block = e
            .doc
            .blocks
            .iter()
            .position(|b| b.text.starts_with("甲乙丙丁"))
            .unwrap();
        e.set_caret(block, "甲乙丙".len());
        let offset = e.markdown_offset();

        // 切到源码：偏移必须落在同一处
        let mut src_ed = Editor::from_source(src);
        src_ed.set_markdown_offset(offset);
        assert_eq!(src_ed.caret.byte, offset);
        assert_eq!(src_ed.doc.blocks.len(), 1);

        // 再切回渲染：块与块内字节要还原
        let mut back = Editor::from_markdown(&src_ed.source_text());
        back.set_markdown_offset(src_ed.caret.byte);
        assert_eq!(back.caret.block, block);
        assert_eq!(back.caret.byte, "甲乙丙".len());
    }

    #[test]
    fn source_mode_on_empty_document_has_one_block() {
        let mut e = Editor::from_source("");
        assert_eq!(e.doc.blocks.len(), 1);
        e.insert_text("# 你好");
        assert_eq!(e.document_text(), "# 你好");
        // 空光标块也要能排版（空代码块不能算出负高度）
        assert!(e.layout.height_of(0) >= 0.0);
    }

    #[test]
    fn source_mode_hides_the_code_header() {
        let bare = Editor::from_source("a\nb\n");
        assert!(bare.layout.metrics().bare_code);
        let normal = Editor::from_markdown("```\na\nb\n```\n");
        // 同样的两行代码：不带头部的那份高度正好少一行（代码块字号是 0.9 倍）
        let lh = bare.layout.metrics().line_height() as f64 * 0.9;
        let diff = normal.layout.height_of(0) - bare.layout.height_of(0);
        assert!(
            (diff - lh).abs() < 0.5,
            "源码模式应当比普通代码块少一条头部（差 {diff}，行高 {lh}）"
        );
    }

    #[test]
    fn set_markdown_offset_clamps_out_of_range() {
        let mut e = Editor::from_markdown("短\n");
        e.set_markdown_offset(9_999);
        let last = e.doc.blocks.len() - 1;
        assert_eq!(e.caret.block, last);
        assert_eq!(e.caret.byte, e.doc.blocks[last].text.len());
    }

    // ---------- 0.3.0：剪贴板语义 / 格式键 / 选区 / 自动配对 ----------

    /// 选区复制：整块原样走 `source`，首尾被切到的那块只出选中的那截；
    /// 列表块之间用单换行，别的块之间空一行——粘回去才还是同一份结构
    #[test]
    fn copy_markdown_slices_selection() {
        let mut e = Editor::from_markdown("前段\n\n- 甲\n- 乙\n\n尾段\n");
        // 空行在模型里是空块，真正的文字块下标是 0 / 2 / 3 / 5
        e.anchor = Some(Caret { block: 2, byte: 0 });
        e.caret = Caret { block: 3, byte: 3 };
        assert_eq!(
            e.copy_markdown(),
            "- 甲\n- 乙",
            "列表之间单换行，别多出空行"
        );

        // 跨两个普通段落（中间夹着空行块）：空行不重复计入
        e.anchor = Some(Caret { block: 0, byte: 0 });
        e.caret = Caret { block: 5, byte: 6 };
        assert_eq!(e.copy_markdown(), "前段\n\n- 甲\n- 乙\n\n尾段");
    }

    /// 选区复制成 HTML：只包含选中的文字，不把整篇带出去
    #[test]
    fn copy_html_only_selected() {
        let mut e = Editor::from_markdown("甲段\n\n乙段\n");
        e.anchor = Some(Caret { block: 2, byte: 0 });
        e.caret = Caret { block: 2, byte: 6 };
        let html = e.copy_html();
        assert!(html.contains("乙段"), "选中段要在：{html}");
        assert!(!html.contains("甲段"), "没选中的段不该出现：{html}");
        assert!(!html.contains("<p></p>"), "空行块不该变成空段落：{html}");
    }

    /// Ctrl+D：词边界按字母数字/下划线/连字符算，停在词中间也能整词选中
    #[test]
    fn select_word_expands_both_ways() {
        let mut e = Editor::from_markdown("看 hello-world 这个词\n");
        e.set_caret(0, 6);
        e.select_word();
        let (a, b) = e.selection_range().unwrap();
        assert_eq!(&e.doc.blocks[0].text[a.byte..b.byte], "hello-world");
    }

    /// Ctrl+L：整行；Ctrl+E：同一样式那一段
    #[test]
    fn select_line_and_style() {
        let mut e = Editor::from_markdown("前 **粗** 后\n");
        e.set_caret(0, 7);
        e.select_style_range();
        let (a, b) = e.selection_range().unwrap();
        let picked = &e.doc.blocks[0].text[a.byte..b.byte];
        assert!(picked.contains("粗"), "样式段应覆盖加粗那几个字：{picked}");

        e.anchor = None;
        e.set_caret(0, 2);
        e.select_line();
        let (a, b) = e.selection_range().unwrap();
        assert_eq!(a.byte, 0);
        assert_eq!(b.byte, e.doc.blocks[0].text.len());
    }

    /// Ctrl+1..6 / Ctrl+Alt+0：标题与正文互转，一步撤销回得去
    #[test]
    fn heading_keys_switch_kind() {
        let mut e = Editor::from_markdown("标题\n");
        e.set_caret(0, 1);
        e.set_heading(Some(2));
        assert!(matches!(e.doc.blocks[0].kind, BlockKind::Heading(2)));
        assert_eq!(e.markdown(), "## 标题\n");

        e.shift_heading(1);
        assert!(matches!(e.doc.blocks[0].kind, BlockKind::Heading(3)));
        e.set_heading(None);
        assert!(matches!(e.doc.blocks[0].kind, BlockKind::Paragraph));
        assert_eq!(e.markdown(), "标题\n");

        e.undo();
        assert!(
            matches!(e.doc.blocks[0].kind, BlockKind::Heading(3)),
            "撤销要回到「标题」那一步"
        );
    }

    /// 代码块/表格这类块不能改成标题：按了就当没按，绝不能切坏模型
    #[test]
    fn heading_keys_skip_unswitchable_blocks() {
        let mut e = Editor::from_markdown("```\ncode\n```\n");
        e.set_caret(0, 0);
        e.set_heading(Some(1));
        assert!(matches!(e.doc.blocks[0].kind, BlockKind::CodeFence(_)));
    }

    /// 块级格式：整段换过去，同一种再来一次回正文；有序列表按顺序编号
    #[test]
    fn set_kind_switches_blocks_and_toggles_back() {
        let mut e = Editor::from_markdown("甲\n乙\n");
        e.anchor = Some(Caret { block: 0, byte: 0 });
        e.caret = Caret { block: 1, byte: 0 };
        e.set_kind(BlockKind::Ordered(1));
        assert_eq!(e.markdown(), "1. 甲\n2. 乙\n");
        e.set_kind(BlockKind::Ordered(1));
        assert_eq!(e.markdown(), "甲\n\n乙\n");

        e.set_kind(BlockKind::Quote);
        assert_eq!(e.markdown(), "> 甲\n> 乙\n");
        e.set_kind(BlockKind::Task(false));
        assert_eq!(e.markdown(), "- [ ] 甲\n- [ ] 乙\n");
    }

    /// 插入代码块与分隔线：落在光标块之后，光标进新块
    #[test]
    fn insert_code_block_and_divider() {
        let mut e = Editor::from_markdown("前言\n");
        e.set_caret(0, 0);
        e.insert_code_block();
        assert_eq!(e.caret.block, 1);
        assert_eq!(e.markdown(), "前言\n\n```\n```\n");
        e.insert_divider();
        assert_eq!(e.markdown(), "前言\n\n```\n```\n---\n");
    }
    /// Alt+↑/↓：整段换位置，光标跟着这一段走
    #[test]
    fn move_block_swaps_with_neighbour() {
        let mut e = Editor::from_markdown("甲\n\n乙\n");
        e.set_caret(0, 0);
        e.move_block(1);
        assert_eq!(e.markdown(), "乙\n\n甲\n");
        assert_eq!(e.caret.block, 2, "光标跟着换到新位置的那一段");
    }

    /// 自动配对：敲左括号补右括号并把光标夹在中间；停在右括号前只挪光标
    #[test]
    fn heading_at_walks_up_to_the_owning_section() {
        let mut e = Editor::from_markdown("# 第一章\n\n正文一\n\n## 小节\n\n正文二\n");
        e.set_caret(2, 0);
        assert_eq!(e.heading_at().as_deref(), Some("第一章"));
        e.set_caret(6, 0);
        assert_eq!(e.heading_at().as_deref(), Some("小节"));
        e.set_caret(0, 0);
        assert_eq!(e.heading_at().as_deref(), Some("第一章"));
    }

    #[test]
    fn smart_tab_jumps_out_of_an_inline_pair() {
        // `(a|)`：Tab 跳到右括号之后，不插空格
        let mut e = Editor::from_markdown("(a)\n");
        e.set_caret(0, 2);
        assert!(e.smart_tab());
        assert_eq!(e.caret.byte, 3);
        assert_eq!(e.doc.blocks[0].text, "(a)", "文本一个字节都不该动");

        // 中文括号同理
        let mut e = Editor::from_markdown("见（上图）说明\n");
        e.set_caret(0, "见（上图".len());
        assert!(e.smart_tab());
        assert_eq!(e.caret.byte, "见（上图）".len());

        // 光标后面没有闭合符：不吞 Tab，交给缩进
        let mut e = Editor::from_markdown("正文\n");
        e.set_caret(0, 2);
        assert!(!e.smart_tab());

        // 代码块里不跳：那里 Tab 就是缩进
        let mut e = Editor::from_markdown("```\n(a)\n```\n");
        e.set_caret(1, 2);
        assert!(!e.smart_tab());
    }

    #[test]
    fn typed_pairs_and_skips_closer() {
        let mut e = Editor::from_markdown("x\n");
        e.set_caret(0, 1);
        assert!(e.typed("（"));
        assert_eq!(e.doc.blocks[0].text, "x（）");
        assert_eq!(e.caret.byte, "x（".len(), "光标夹在中间");

        // 再敲一次「）」：跳过已有右符，不会变成 `（））`
        assert!(e.typed("）"));
        assert_eq!(e.doc.blocks[0].text, "x（）");
        assert_eq!(e.caret.byte, "x（）".len());
    }

    /// 回车把一段切成两段，撤销必须把两段合回一段（以前会残留后半段）
    #[test]
    fn tmp_enter_undo() {
        let mut e = Editor::from_markdown("abcdef\n");
        e.set_caret(0, 3);
        e.enter();
        let after: Vec<String> = e.doc.blocks.iter().map(|b| b.text.clone()).collect();
        assert_eq!(after, vec!["abc", "def"]);
        e.undo();
        let undone: Vec<String> = e.doc.blocks.iter().map(|b| b.text.clone()).collect();
        assert_eq!(undone, vec!["abcdef"]);
        assert_eq!(e.caret, Caret { block: 0, byte: 3 });
        e.redo();
        let redone: Vec<String> = e.doc.blocks.iter().map(|b| b.text.clone()).collect();
        assert_eq!(redone, vec!["abc", "def"]);
    }

    /// 退格合并两块，撤销要把被吃掉的那块还回来
    #[test]
    fn backspace_merge_undo_restores_both_blocks() {
        let mut e = Editor::from_markdown("abc\ndef\n");
        e.set_caret(1, 0);
        e.backspace();
        let merged: Vec<String> = e.doc.blocks.iter().map(|b| b.text.clone()).collect();
        assert_eq!(merged[0], "abcdef");
        e.undo();
        let undone: Vec<String> = e.doc.blocks.iter().map(|b| b.text.clone()).collect();
        assert_eq!(undone, vec!["abc", "def"]);
    }

    /// 粘一次三行，Ctrl+Z 一次就该全退回去
    #[test]
    fn paste_lines_is_one_undo_step() {
        let mut e = Editor::from_markdown("头\n");
        e.set_caret(0, 3);
        e.paste_lines("a\nb\nc");
        let pasted: Vec<String> = e.doc.blocks.iter().map(|b| b.text.clone()).collect();
        assert_eq!(pasted, vec!["头a", "b", "c"]);
        e.undo();
        let undone: Vec<String> = e.doc.blocks.iter().map(|b| b.text.clone()).collect();
        assert_eq!(undone, vec!["头"], "整次粘贴应当一条撤销就退回");
        assert_eq!(e.caret, Caret { block: 0, byte: 3 });
    }

    /// 空的一对括号退格：一次删两个
    #[test]
    fn backspace_removes_empty_pair() {
        let mut e = Editor::from_markdown("x\n");
        e.set_caret(0, 1);
        e.typed("(");
        assert_eq!(e.doc.blocks[0].text, "x()");
        assert!(e.pair_backspace());
        assert_eq!(e.doc.blocks[0].text, "x");
    }

    /// Ctrl+K：把选中的文字变成链接，URL 处选中好直接改
    #[test]
    fn link_selection_wraps_text() {
        let mut e = Editor::from_markdown("点这里\n");
        e.anchor = Some(Caret { block: 0, byte: 0 });
        e.caret = Caret { block: 0, byte: 9 };
        assert!(e.link_selection());
        assert_eq!(e.doc.blocks[0].text, "[点这里](url)");
        let (a, b) = e.selection_range().unwrap();
        assert_eq!(&e.doc.blocks[0].text[a.byte..b.byte], "url");
    }

    /// 撇号后面紧跟字母（don't / it's）不该被配成一对引号
    #[test]
    fn typed_quote_does_not_pair_after_letter() {
        let mut e = Editor::from_markdown("don\n");
        e.set_caret(0, 3);
        // 返回 false = 不接管，调用方按普通输入插一个字
        assert!(!e.typed("'"));
        e.insert_text("'");
        assert_eq!(e.doc.blocks[0].text, "don'");
        assert!(!e.typed("t"));
        e.insert_text("t");
        assert_eq!(e.doc.blocks[0].text, "don't");
        // 空白后面仍然照常配一对
        let mut e = Editor::from_markdown("a \n");
        e.set_caret(0, 2);
        assert!(e.typed("'"));
        assert_eq!(e.doc.blocks[0].text, "a ''");
    }

    /// 粘多行纯文本：逐行成段，不续列表 / 引用前缀，层级不继承
    #[test]
    fn paste_lines_does_not_continue_list_prefix() {
        let mut e = Editor::from_markdown("- 第一项\n");
        let n = e.doc.blocks[0].text.len();
        e.set_caret(0, n);
        e.paste_lines("续写\n第二行\r\n第三行");
        let texts: Vec<String> = e.doc.blocks.iter().map(|b| b.text.clone()).collect();
        assert_eq!(texts[0], "第一项续写");
        assert_eq!(texts[1], "第二行");
        assert_eq!(texts[2], "第三行");
        assert!(
            e.doc.blocks[1..]
                .iter()
                .all(|b| b.kind == BlockKind::Paragraph && b.indent == 0),
            "粘贴出来的段落不该变成列表项"
        );
    }

    /// 空行照样留段（粘一份带空行的清单进来，空行不能被吃掉）
    #[test]
    fn paste_lines_keeps_blank_lines() {
        let mut e = Editor::from_markdown("头\n");
        e.set_caret(0, 3);
        e.paste_lines("a\n\nb");
        let texts: Vec<String> = e.doc.blocks.iter().map(|b| b.text.clone()).collect();
        assert_eq!(texts, vec!["头a", "", "b"]);
    }
}

#[test]
fn section_fold_hides_children_until_caret_walks_in() {
    let src = "# 一\n\n正文一\n\n## 一节\n\n正文二\n\n# 二\n\n正文三\n";
    let mut ed = Editor::from_markdown(src);
    let full = ed.layout.total_height();
    let hidden_idx = (0..ed.doc.blocks.len())
        .find(|&i| ed.doc.blocks[i].text.contains("正文二"))
        .unwrap();

    assert_eq!(ed.toggle_section_fold(0), Some(true));
    assert!(ed.is_section_folded(0));
    assert!(ed.layout.is_hidden(ed.doc.blocks[hidden_idx].id));
    assert!(ed.layout.total_height() < full, "藏起来的块不该占高度");

    // 光标走进去就地展开，高度回到原样
    ed.set_caret(hidden_idx, 0);
    assert!(!ed.is_section_folded(0));
    assert!((ed.layout.total_height() - full).abs() < 0.01);
}

#[test]
fn section_fold_stops_at_same_level_heading() {
    let src = "# 一\n\n正文一\n\n# 二\n\n正文二\n";
    let mut ed = Editor::from_markdown(src);
    let second = (0..ed.doc.blocks.len())
        .find(|&i| ed.doc.blocks[i].text.contains("正文二"))
        .unwrap();
    ed.toggle_section_fold(0);
    assert!(!ed.layout.is_hidden(ed.doc.blocks[0].id), "标题自己留着");
    assert!(
        !ed.layout.is_hidden(ed.doc.blocks[second].id),
        "同级标题之后不归它管"
    );
}
