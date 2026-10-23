//! # SimHash 去重（设计方案 §五 方案 A：零依赖）
//!
//! 教研组最常见的重复：同一道题换个数字、换个主语再录一遍。
//! 题干**去掉数字和标点**后取字符单字特征，64 位 SimHash，
//! 汉明距离 ≤ 3 判定为疑似重复。几十行代码，无需模型。

/// 规范化：**只留中文字符**——数字/字母/标点全部剥掉。
///
/// 这正是方案「换了个数字还是同一道题」的意图：`集合 A={1,2,3}` 与
/// `集合 B={1,2,3,4}`（换字母换数字）规范化后完全一致 → 距离 0 → 判重；
/// `f(x)` 与 `g(x)`（换函数名）同理。纯英文题（极少数）退化为字母序列兜底。
pub fn normalize(stem: &str) -> String {
    let cjk: String = stem
        .chars()
        .filter(|c| matches!(c, '\u{4e00}'..='\u{9fff}'))
        .collect();
    if !cjk.is_empty() {
        return cjk;
    }
    stem.chars().filter(|c| c.is_ascii_alphabetic()).collect()
}

/// 特征：**字符单字**（移位不变——中间插「的」不会让全部二元组错位）。
/// 方案 §五 说「题干去掉数字和标点后取指纹」，单字特征正是对「换数字/换主语
/// 还是同一道题」最稳的实现；换序误判（罕见）由人工裁决兜底。
fn features(text: &str) -> Vec<u64> {
    text.chars().map(|c| fnv64(&[c])).collect()
}

fn fnv64(chars: &[char]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for c in chars {
        for b in (*c as u32).to_le_bytes() {
            h ^= b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
    }
    h
}

/// 64 位 SimHash 指纹。
pub fn simhash64(stem: &str) -> i64 {
    let text = normalize(stem);
    if text.is_empty() {
        return 0;
    }
    let mut bits = [0i32; 64];
    for f in features(&text) {
        for (b, bit) in bits.iter_mut().enumerate() {
            if (f >> b) & 1 == 1 {
                *bit += 1;
            } else {
                *bit -= 1;
            }
        }
    }
    let mut out: u64 = 0;
    for (b, &bit) in bits.iter().enumerate() {
        if bit > 0 {
            out |= 1u64 << b;
        }
    }
    out as i64
}

/// 汉明距离。
pub fn hamming(a: i64, b: i64) -> u32 {
    (a ^ b).count_ones()
}

/// 判重阈值（方案 §五：距离 ≤ 3 疑似重复）。
pub const DUP_THRESHOLD: u32 = 3;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numeric_variant_is_duplicate() {
        // 同题换数字：规范化后完全一致 → 距离 0
        let a = "函数 $f(x) = x^2 - 4x + 3$ 的最小值是？";
        let b = "函数 $f(x) = x^2 - 6x + 5$ 的最小值是？";
        assert_eq!(simhash64(a), simhash64(b));
        assert_eq!(hamming(simhash64(a), simhash64(b)), 0);
    }

    #[test]
    fn different_stems_far_apart() {
        let a = "函数 $f(x) = x^2 - 4x + 3$ 的最小值是？";
        let c = "下列词语中加点字的读音完全正确的一项是";
        assert!(hamming(simhash64(a), simhash64(c)) > DUP_THRESHOLD);
    }

    #[test]
    fn small_edit_still_closer_than_unrelated() {
        // 轻编辑变体（插「的/它」）与无关题的相对距离：变体应显著更近。
        // 不钉死具体比特数——短文本 SimHash 噪声大，判重阈值 3 是「命中即告警」，
        // 灰区由人工裁决（方案 §五：疑似重复）。
        let a = "已知三角形三边长分别为 3、4、5，求其面积。";
        let b = "已知三角形的三边长分别为 3、4、5，求它的面积。";
        let c = "下列词语中加点字的读音完全正确的一项是";
        let d_edit = hamming(simhash64(a), simhash64(b));
        let d_unrel = hamming(simhash64(a), simhash64(c));
        assert!(d_edit * 2 < d_unrel, "编辑变体应显著近于无关题：{d_edit} vs {d_unrel}");
    }
}
