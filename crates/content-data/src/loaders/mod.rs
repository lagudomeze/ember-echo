//! 每个领域一个 loader 文件；**不得**在一个 loader 里加入另一个领域的 enum 变体。

pub mod ai_loader;
pub mod challenge_loader;
pub mod damage_loader;
pub mod effect_loader;
pub mod event_loader;
pub mod object_loader;
pub mod scenario_loader;
pub mod surface_loader;
pub mod variant_loader;
