//! 单选下拉（combo box）：底子是 gpui-kit 的 shadcn `Select`。
//!
//! 弹出层、搜索框、键盘导航、浮层定位、点外面收起都由组件库负责，宿主只管喂选项、
//! 报当前值、收结果。以前设置窗那两个下拉是手绘的 `absolute()` 浮层：要自己管
//! 「挂在最后一个子节点才不被盖住」、`on_mouse_down_out` 收起、当前项打 `✓`、
//! 触发框的边框高亮——每加一个下拉就复制一遍，还容易漏。换成一个 `ComboBox`
//! 之后，语言、主题样式、更新源三处共用同一份实现，版式也和 DbGlass 对齐。
//!
//! gpui-kit 的 state 类型要 `Window` 才能建，而设置窗的控件在视图构造时就摆好了，
//! 所以 state 在**首帧渲染**时懒建，选项与选中值在那时回灌（与 DbGlass 的
//! `ui/combo.rs` 同一套做法，那边带完整测试）。

use std::rc::Rc;

use gpui::{
    App, Context, Entity, IntoElement, Render, SharedString, Subscription, Window, div, prelude::*,
    px,
};
use gpui_kit::component::searchable_list::{SearchableListItem, SearchableVec};
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::{FocusableExt, IndexPath, Sizable};

use crate::i18n;

/// 用户从弹出层里挑了一项；参数是那一项的 `ComboOption::value`。
pub(crate) type ComboSelectCallback = Rc<dyn Fn(&str, &mut Window, &mut App) + 'static>;

/// 一行选项：`value` 是判等 / 落盘用的机器值，`label` 是给人看的。
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct ComboOption {
    pub(crate) value: String,
    pub(crate) label: String,
}

impl ComboOption {
    pub(crate) fn new(value: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
        }
    }
}

impl SearchableListItem for ComboOption {
    type Value = String;

    fn title(&self) -> SharedString {
        SharedString::from(self.label.clone())
    }

    fn value(&self) -> &Self::Value {
        &self.value
    }
}

type ComboDelegate = SearchableVec<ComboOption>;

pub(crate) struct ComboBox {
    /// 触发框与弹出层的宽度
    width: f32,
    /// 弹出层带不带搜索框。三两项的短表（更新源、明暗）关掉：过滤两行反而多一步。
    searchable: bool,
    selected: String,
    options: Vec<ComboOption>,
    on_select: Option<ComboSelectCallback>,
    /// 首帧建好的 kit state
    state: Option<Entity<SelectState<ComboDelegate>>>,
    subscriptions: Vec<Subscription>,
    pending_options: bool,
    pending_selected: bool,
}

impl ComboBox {
    pub(crate) fn new(
        width: f32,
        options: Vec<ComboOption>,
        selected: impl Into<String>,
        cx: &mut Context<Self>,
    ) -> Self {
        let _ = cx;
        Self {
            width,
            searchable: true,
            selected: selected.into(),
            options,
            on_select: None,
            state: None,
            subscriptions: Vec::new(),
            pending_options: true,
            pending_selected: true,
        }
    }

    /// 短表关掉弹出层的搜索框（两三行的固定选项，过滤帮不上忙）。
    pub(crate) fn searchable(mut self, searchable: bool) -> Self {
        self.searchable = searchable;
        self
    }

    pub(crate) fn on_select(mut self, callback: ComboSelectCallback) -> Self {
        self.on_select = Some(callback);
        self
    }

    /// 换选项表（语言列表会随 `langs/` 目录里的文件变），并重新对齐当前选中项。
    pub(crate) fn set_options(&mut self, options: Vec<ComboOption>, cx: &mut Context<Self>) {
        if self.options == options {
            return;
        }
        self.options = options;
        self.pending_options = true;
        self.pending_selected = true;
        cx.notify();
    }

    /// 报当前值。宿主每帧调，值没变就什么都不做。
    pub(crate) fn set_selected(&mut self, value: impl Into<String>, cx: &mut Context<Self>) {
        let value = value.into();
        if self.selected == value {
            return;
        }
        self.selected = value;
        self.pending_selected = true;
        cx.notify();
    }

    /// 首帧建 kit state，并把它的确认事件接上。
    fn ensure_state(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.state.is_some() {
            return;
        }
        let selected_index = self
            .options
            .iter()
            .position(|option| option.value == self.selected)
            .map(IndexPath::new);
        let items = SearchableVec::new(self.options.clone());
        let state = cx.new(|cx| {
            SelectState::new(items, selected_index, window, cx).searchable(self.searchable)
        });
        self.subscriptions.push(cx.subscribe_in(
            &state,
            window,
            |this, _state, event: &SelectEvent<ComboDelegate>, window, cx| {
                if let SelectEvent::Confirm(Some(value)) = event {
                    let value = value.clone();
                    if let Some(callback) = this.on_select.clone() {
                        callback(&value, window, cx);
                    }
                }
            },
        ));
        self.state = Some(state);
        self.pending_options = true;
        self.pending_selected = true;
    }

    /// 回灌排队中的选项 / 选中值（这两件事都要 `Window`）。
    fn flush(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(state) = self.state.clone() else {
            return;
        };
        if self.pending_options {
            self.pending_options = false;
            let items = SearchableVec::new(self.options.clone());
            state.update(cx, |state, cx| state.set_items(items, window, cx));
        }
        if self.pending_selected {
            self.pending_selected = false;
            let selected = self.selected.clone();
            state.update(cx, |state, cx| {
                state.set_selected_value(&selected, window, cx);
            });
        }
    }
}

impl Render for ComboBox {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        self.ensure_state(window, cx);
        self.flush(window, cx);
        let state = self.state.clone().expect("combo state");
        let search_placeholder = SharedString::from(i18n::t("common.search").to_string());
        div().w(px(self.width)).child(
            Select::new(&state)
                .search_placeholder(search_placeholder)
                .highlight_matches(true)
                .menu_width(px(self.width))
                .cleanable(false)
                .focus_ring(false)
                .xsmall(),
        )
    }
}
