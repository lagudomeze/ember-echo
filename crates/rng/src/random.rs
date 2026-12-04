//! 可复现的随机源（Bevy 资源）。
//!
//! 全局一个随机流：命中、暴击、掉落都从这里取，**调用顺序由上层系统顺序保证**，
//! 同一个种子 + 同一串调用 = 同一结果。

use bevy_ecs::prelude::*;
use rand::SeedableRng;
use rand::rngs::StdRng;

/// 默认随机种子：没有显式种子时仍可复现（与内容层约定一致）。
const DEFAULT_SEED: u64 = 0xE6E0_0001;

/// 可复现的随机源。
#[derive(Resource, Debug)]
pub struct Random(StdRng);

impl Random {
    /// 用固定种子构造（测试 / 回放）。
    pub fn from_seed(seed: u64) -> Self {
        Self(StdRng::seed_from_u64(seed))
    }

    /// 重置种子（重开 / 回放跳转）。
    pub fn reseed(&mut self, seed: u64) {
        self.0 = StdRng::seed_from_u64(seed);
    }

    /// 底层随机源：调用方需要 `rand` 的通用 API 时用。
    pub fn rng(&mut self) -> &mut StdRng {
        &mut self.0
    }

    /// 半开区间 `0..len` 的随机下标（`len == 0` 返回 0，调用方先判空）。
    ///
    /// 业务层只需要"从 N 个里挑一个"时用这个，避免为 `rand` 的 trait 直接加依赖。
    pub fn choose_index(&mut self, len: usize) -> usize {
        if len == 0 {
            return 0;
        }
        use rand::RngExt;
        self.0.random_range(0..len)
    }
}

impl Default for Random {
    fn default() -> Self {
        Self::from_seed(DEFAULT_SEED)
    }
}

#[cfg(test)]
mod tests {
    use rand::RngExt;

    use super::*;

    #[test]
    fn same_seed_same_sequence() {
        let mut first = Random::from_seed(7);
        let mut second = Random::from_seed(7);
        for _ in 0..64 {
            assert_eq!(
                first.rng().random_range(0..1_000_000_i32),
                second.rng().random_range(0..1_000_000_i32)
            );
        }
    }

    #[test]
    fn choose_index_stays_in_range() {
        let mut random = Random::from_seed(11);
        for len in 1..6 {
            for _ in 0..32 {
                assert!(random.choose_index(len) < len);
            }
        }
        assert_eq!(random.choose_index(0), 0, "空集合返回 0");
    }

    #[test]
    fn reseed_restarts_the_sequence() {
        let mut random = Random::from_seed(7);
        let first: Vec<i32> = (0..8)
            .map(|_| random.rng().random_range(0..1_000_000))
            .collect();
        random.reseed(7);
        let second: Vec<i32> = (0..8)
            .map(|_| random.rng().random_range(0..1_000_000))
            .collect();
        assert_eq!(first, second);
    }
}
