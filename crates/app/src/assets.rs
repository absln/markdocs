//! 标题栏那枚更新图标是唯一的位图资源，其余图标都是自绘文字。
//!
//! `gpui-kit` 自己的图标 / 字体资产从它那儿透传，免得把它的清单抄一遍。

use std::borrow::Cow;

use gpui::{AssetSource, Result, SharedString};

pub(crate) struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        match path {
            "icons/update.svg" => Ok(Some(Cow::Borrowed(include_bytes!(
                "../assets/icons/update.svg"
            )))),
            _ => gpui_kit::assets::Assets.load(path),
        }
    }

    fn list(&self, _: &str) -> Result<Vec<SharedString>> {
        Ok(Vec::new())
    }
}
