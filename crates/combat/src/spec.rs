//! 伤害规格：闪避判定与减伤各自独立实现。

use core::marker::PhantomData;

use bevy_ecs::prelude::*;

use crate::formula::DamageFormula;
use crate::hit::{AccuracyVsEvasion, EvasionCheck, NeverMiss};
use crate::mitigation::{ArmorThenResistance, DamageReduction, ResistanceOnly};

/// 一种伤害的规格。
pub trait DamageSpec: Component + 'static {
    type Evasion: EvasionCheck;
    type Reduction: DamageReduction;
}

/// 挂在容器上的伤害组件。
#[derive(Component)]
pub struct DealsDamage<S: DamageSpec> {
    pub formula: DamageFormula,
    pub hits: u8,
    marker: PhantomData<S>,
}

impl<S: DamageSpec> Clone for DealsDamage<S> {
    fn clone(&self) -> Self {
        Self {
            formula: self.formula.clone(),
            hits: self.hits,
            marker: PhantomData,
        }
    }
}

impl<S: DamageSpec> Default for DealsDamage<S> {
    fn default() -> Self {
        Self {
            formula: DamageFormula::default(),
            hits: 1,
            marker: PhantomData,
        }
    }
}

impl<S: DamageSpec> DealsDamage<S> {
    pub fn new(formula: DamageFormula) -> Self {
        Self {
            formula,
            hits: 1,
            marker: PhantomData,
        }
    }
}

#[derive(Component, Debug, Clone, Copy, Default)]
pub struct Physical;

impl DamageSpec for Physical {
    type Evasion = AccuracyVsEvasion;
    type Reduction = ArmorThenResistance;
}

#[derive(Component, Debug, Clone, Copy, Default)]
pub struct Fire;

impl DamageSpec for Fire {
    type Evasion = NeverMiss;
    type Reduction = ResistanceOnly;
}

#[derive(Component, Debug, Clone, Copy, Default)]
pub struct Arcane;

impl DamageSpec for Arcane {
    type Evasion = NeverMiss;
    type Reduction = ResistanceOnly;
}

pub type PhysicalDamage = DealsDamage<Physical>;
pub type FireDamage = DealsDamage<Fire>;
pub type ArcaneDamage = DealsDamage<Arcane>;
