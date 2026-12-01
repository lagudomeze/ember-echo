//! 距离衰减：实现者决定每一环的倍率。

use value::{Factor, Milli};

/// 距离衰减：实现者决定每一环的倍率。
///
/// 机制层不预设形状（环表 / 线性 / 无衰减都行）。
///
/// **没有衰减组件时**：用 `Option<&F>` 调用即可——`Option<&F>` 自己实现了
/// [`Falloff`]，`None` 时按全额处理。
pub trait Falloff {
    /// 第 `ring` 环的倍率。
    fn factor(&self, ring: u32) -> Factor;

    /// 把衰减作用到伤害上。
    fn apply(&self, ring: u32, damage: Milli) -> Milli
    where
        Self: Sized,
    {
        damage * self.factor(ring)
    }
}

impl<F: Falloff + ?Sized> Falloff for Option<&F> {
    fn factor(&self, ring: u32) -> Factor {
        match self {
            Some(falloff) => falloff.factor(ring),
            None => Factor::ONE,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 具体实现：环表。
    struct Rings(&'static [Factor]);

    impl Falloff for Rings {
        fn factor(&self, ring: u32) -> Factor {
            let len = self.0.len();
            assert!(len > 0, "测试环表非空");
            self.0[(ring as usize).min(len - 1)]
        }
    }

    static FIREBALL: [Factor; 2] = [Factor::ONE, Factor::from_percent(50)];

    #[test]
    fn ring_table_is_clamped_to_last_ring() {
        let rings = Rings(&FIREBALL);
        assert_eq!(rings.factor(0), Factor::ONE);
        assert_eq!(rings.factor(1), Factor::from_percent(50));
        assert_eq!(rings.factor(9), Factor::from_percent(50));
    }

    #[test]
    fn no_falloff_means_full_damage() {
        let rings = Rings(&FIREBALL);
        let with: Option<&Rings> = Some(&rings);
        let without: Option<&Rings> = None;

        assert_eq!(with.factor(1), Factor::from_percent(50));
        assert_eq!(without.factor(1), Factor::ONE);
        assert_eq!(
            without.apply(1, Milli::from_int(20)),
            Milli::from_int(20),
            "没有衰减 = 全额"
        );
        assert_eq!(
            with.apply(1, Milli::from_int(20)),
            Milli::from_int(10),
            "第二环 ×0.5"
        );
    }
}
