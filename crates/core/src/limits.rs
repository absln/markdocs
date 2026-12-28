//! 打开门限：整篇驻留的架构下，超大 `.md` 打开就是白屏好几秒，
//! 先把代价说清楚，特别大的直接不打开。

/// 打开一份文件要付的代价分档
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum OpenGate {
    Ok,
    /// 能打开，但先提醒一下
    Warn,
    /// 不打开
    Refuse,
}

/// 20 MB 起提醒（本机实测打开约 1 秒、内存 1 MB 级翻倍），120 MB 起拒绝：
/// 再大就是几十秒白屏 + 内存吃满，不如让用户拆文件
pub const WARN_BYTES: u64 = 20 * 1024 * 1024;
pub const REFUSE_BYTES: u64 = 120 * 1024 * 1024;

pub fn open_gate(bytes: u64) -> OpenGate {
    if bytes >= REFUSE_BYTES {
        OpenGate::Refuse
    } else if bytes >= WARN_BYTES {
        OpenGate::Warn
    } else {
        OpenGate::Ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gate_splits_on_size() {
        assert_eq!(open_gate(0), OpenGate::Ok);
        assert_eq!(open_gate(WARN_BYTES - 1), OpenGate::Ok);
        assert_eq!(open_gate(WARN_BYTES), OpenGate::Warn);
        assert_eq!(open_gate(REFUSE_BYTES - 1), OpenGate::Warn);
        assert_eq!(open_gate(REFUSE_BYTES), OpenGate::Refuse);
    }
}
