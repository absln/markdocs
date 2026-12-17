//! UTF-8 字节 / UTF-16 code unit / 字素簇 三种偏移量的互转。
//!
//! 这三套偏移量在编辑器里同时存在，一个都不能省：
//! - Rust `String` 索引是**字节**；
//! - 平台 IME（macOS NSTextInputClient、Windows TSF/IMM32、Linux IM）和剪贴板按 **UTF-16**；
//! - 光标左右移动、退格一个字、点击命中，必须按**字素簇**。

/// 该字符是否并入前一个字素簇（Unicode 扩展字素簇的近似实现）。
fn is_extend(c: char) -> bool {
    matches!(c as u32,
        0x0300..=0x036F |   // combining diacritical marks
        0x0483..=0x0489 |
        0x0591..=0x05BD |
        0x0610..=0x061A |
        0x064B..=0x065F |
        0x0670 |
        0x06D6..=0x06DC |
        0x0900..=0x0903 |
        0x093A..=0x094F |
        0x0E31 | 0x0E34..=0x0E3A |
        0x1AB0..=0x1AFF |
        0x1DC0..=0x1DFF |
        0x200C |            // ZWNJ
        0x200D |            // ZWJ
        0x20D0..=0x20F0 |
        0xFE00..=0xFE0F |   // variation selectors
        0xFE20..=0xFE2F |
        0x1F3FB..=0x1F3FF | // emoji 肤色修饰符
        0xE0020..=0xE007F | // tag characters（旗帜序列）
        0xE0100..=0xE01EF
    )
}

fn is_regional_indicator(c: char) -> bool {
    matches!(c as u32, 0x1F1E6..=0x1F1FF)
}

/// 遍历字素簇起点。
fn for_each_cluster(s: &str, mut f: impl FnMut(usize)) {
    let mut prev: Option<char> = None;
    let mut ri_run = 0usize;
    for (byte, c) in s.char_indices() {
        let new_cluster = match prev {
            None => true,
            Some(p) => {
                if p == '\u{200D}' {
                    false // ZWJ 之后的字符并入同一簇（emoji 家庭等）
                } else if is_extend(c) {
                    false
                } else if is_regional_indicator(c) && is_regional_indicator(p) {
                    ri_run % 2 == 0 // 国旗：两个 RI 一个簇
                } else {
                    true
                }
            }
        };
        if new_cluster {
            f(byte);
            ri_run = usize::from(is_regional_indicator(c));
        } else if is_regional_indicator(c) {
            ri_run += 1;
        }
        prev = Some(c);
    }
}

/// 该字节位置是否落在字素簇边界上。
pub fn is_cluster_boundary(s: &str, byte: usize) -> bool {
    if byte == 0 || byte >= s.len() {
        return true;
    }
    let mut ok = false;
    for_each_cluster(s, |b| {
        if b == byte {
            ok = true;
        }
    });
    ok
}

pub fn grapheme_count(s: &str) -> usize {
    let mut n = 0;
    for_each_cluster(s, |_| n += 1);
    n
}

pub fn byte_to_grapheme(s: &str, byte: usize) -> usize {
    let byte = byte.min(s.len());
    let mut n = 0;
    for_each_cluster(s, |b| {
        if b < byte {
            n += 1;
        }
    });
    n
}

pub fn grapheme_to_byte(s: &str, grapheme: usize) -> usize {
    let mut idx = s.len();
    let mut n = 0;
    let mut done = false;
    for_each_cluster(s, |b| {
        if !done && n == grapheme {
            idx = b;
            done = true;
        }
        n += 1;
    });
    idx
}

pub fn byte_to_utf16(s: &str, byte: usize) -> usize {
    let byte = byte.min(s.len());
    let mut acc = 0;
    for (b, c) in s.char_indices() {
        if b >= byte {
            break;
        }
        acc += c.len_utf16();
    }
    acc
}

pub fn utf16_to_byte(s: &str, unit: usize) -> usize {
    let mut acc = 0;
    for (b, c) in s.char_indices() {
        if acc >= unit {
            return b;
        }
        acc += c.len_utf16();
    }
    s.len()
}

/// 向左移动 `steps` 个字素簇。
pub fn cluster_step_left(s: &str, byte: usize, steps: usize) -> usize {
    let g = byte_to_grapheme(s, byte);
    grapheme_to_byte(s, g.saturating_sub(steps))
}

/// 向右移动 `steps` 个字素簇。
pub fn cluster_step_right(s: &str, byte: usize, steps: usize) -> usize {
    let g = byte_to_grapheme(s, byte);
    grapheme_to_byte(s, g + steps)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ascii_offsets() {
        let s = "hello";
        assert_eq!(byte_to_utf16(s, 3), 3);
        assert_eq!(utf16_to_byte(s, 3), 3);
        assert_eq!(grapheme_count(s), 5);
    }

    #[test]
    fn cjk_offsets() {
        // 中文：3 字节 / 1 个 UTF-16 单元
        let s = "你好世界";
        assert_eq!(byte_to_utf16(s, 3), 1);
        assert_eq!(utf16_to_byte(s, 2), 6);
        assert_eq!(grapheme_count(s), 4);
        assert_eq!(byte_to_grapheme(s, 6), 2);
        assert_eq!(grapheme_to_byte(s, 3), 9);
    }

    #[test]
    fn emoji_surrogate_pair() {
        // 🦀 = 4 字节 / 2 个 UTF-16 单元
        let s = "a🦀b";
        assert_eq!(byte_to_utf16(s, 5), 3);
        assert_eq!(utf16_to_byte(s, 3), 5);
        assert_eq!(grapheme_count(s), 3);
    }

    #[test]
    fn skin_tone_is_one_cluster() {
        let s = "👍🏽";
        assert_eq!(s.len(), 8);
        assert_eq!(grapheme_count(s), 1);
        assert!(!is_cluster_boundary(s, 4));
        assert!(is_cluster_boundary(s, 0));
        assert!(is_cluster_boundary(s, s.len()));
    }

    #[test]
    fn flag_is_one_cluster() {
        assert_eq!(grapheme_count("🇨🇳"), 1);
    }

    #[test]
    fn combining_marks() {
        let s = "e\u{0301}"; // é 的分解形式
        assert_eq!(grapheme_count(s), 1);
        assert_eq!(cluster_step_left(s, s.len(), 1), 0);
    }

    #[test]
    fn step_around_cjk() {
        let s = "a你好";
        assert_eq!(cluster_step_right(s, 0, 2), 4);
        assert_eq!(cluster_step_left(s, 7, 1), 4);
    }
}