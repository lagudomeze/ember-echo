//! "怎么算 base"：输入、输入过滤、公式与全局配置。

use bevy_asset::{Asset, Handle};
use bevy_ecs::{
    prelude::*,
    query::{QueryData, QueryFilter, ReadOnlyQueryData},
};
use bevy_reflect::TypePath;
use value::Milli;

/// 没有全局配置的公式用它。
///
/// 需要资源存在（`Res<NoParams>`），测试/启动时 `insert_resource(NoParams)`。
#[derive(Asset, TypePath, Default, Clone)]
pub struct NoParams;

/// 可重算的派生值。
///
/// `Input` 描述**自己的**输入（任意 `QueryData`，可含 `NestedQuery` 读关系实体）；
/// 关系修正不在这里，由 [`crate::ComputedMut`] 的关系组负责；
/// 配置文件驱动的全局参数走 [`Computable::Params`]。
pub trait Computable: Component {
    type Input: ReadOnlyQueryData;

    /// 输入变化时触发重算的过滤器；没有可追踪输入时填 `()`（恒真）。
    type InputFilter: QueryFilter;

    /// 全局配置资源；没有参数时填 [`NoParams`]。
    type Params: Asset;

    /// 该组件关联的配置资产；没有资产参数时返回 `None`。
    #[inline]
    fn handle(&self) -> Option<&Handle<Self::Params>> {
        None
    }

    /// 写出派生值的 base；`params` 为 `None` 表示配置资产尚未加载。
    fn compute_base<'w, 's>(
        input: &<Self::Input as QueryData>::Item<'w, 's>,
        params: Option<&Self::Params>,
    ) -> Milli;
}
