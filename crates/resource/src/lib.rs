//! 资源：**池**与**刻度**。
//!
//! - [`Pool`]：当前值 + 派生上限（`Current<P>` / `Max<P>` / `Final<Max<P>>`）；
//! - [`Gauge`]：无上限，只存 current / target。
//!
//! 上限公式写在池描述符的 [`Pool::max_base`] 里，由 `recompute` 写入
//! `Final<Max<P>>`；所有修改都夹到 `[0, max]`。

mod gauge;
mod pool;

pub use gauge::{Gauge, GaugeValue, GaugeView, GaugeViewMut};
pub use pool::{
    Current, FillOnSpawn, Max, Pool, PoolMaxFilter, PoolMaxMut, PoolMut, PoolMutItem, PoolView,
    PoolViewItem, fill_new_pools, recompute_pool_system,
};
