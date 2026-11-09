//! **迁移期差分测试**：同一场景分别跑「参考实现」（本 crate）与「生产实现」（`content`），
//! 断言两者给出相同的可观测结果。
//!
//! ## 为什么需要这个
//!
//! 把机制从 `combat-flows` 搬进 `content` 之后，本 crate 会被删除。删掉之后，
//! 就再没有第二个实现可以对照了——所以**一致性只能在两者并存时验证**。
//!
//! 这些测试是过渡工具：迁移完成、`combat-flows` 删除时，它们随本 crate 一起消失。
//! 留下来的耐久资产是 `docs/design/战斗数值契约-v1.md`（公式与上限表）以及
//! `content` 自己的测试（把断言搬过去，而不是把代码抄过去）。
//!
//! ## 一致性的定义
//!
//! 「一致」指**可观测结果相同**，不是内部表示相同：
//!
//! | 层 | 参考实现 | 生产实现 |
//! |---|---|---|
//! | 数值表示 | 定点 `Value`（1000 倍） | `i32` + 中间 `f32` |
//! | 抗性表示 | `Factor` 数组（按伤害类型下标） | `Vec<ResistEntry>`（按字符串 key） |
//! | 观测口径 | 结算后的最终伤害 | 结算后的最终伤害 |
//!
//! 因此断言允许 **±1 的舍入差**：`content` 在管线末尾 `round()` 一次，
//! 参考实现全程整数。差 1 点属于表示差异，不是规则差异。

use combat_flows::actor::{
    Affinity, CombatStats as RefStats, DamageReduction as RefReduction, DamageType as RefKind,
    Penetrations as RefPen, Resistances as RefResist,
};
use combat_flows::damage::{Attack, Hit as RefHit, resolve_attack};
use content::combat::contest::Hit as ContentHit;
use content::combat::systems::damage_stages;
use content::components::{
    CombatStats as ContentStats, DamageReduction as ContentReduction, Penetrations as ContentPen,
    Resistances as ContentResist,
};
use content::loaders::damage_loader::{DamageTypeAsset, PowerKind};
use prototype::combat::Contest;
use prototype::value::{Factor, Value};
use rand::SeedableRng;
use rand::rngs::StdRng;

/// 允许的表示误差（见模块文档）。
const TOLERANCE: i32 = 1;

fn assert_close(content: i32, reference: i32, what: &str, case: &str) {
    let delta = (content - reference).abs();
    assert!(
        delta <= TOLERANCE,
        "{what} 不一致（{case}）：content={content} reference={reference} 差={delta}"
    );
}

fn rng() -> StdRng {
    StdRng::seed_from_u64(0xC0FFEE)
}

// ---------------------------------------------------------------------------
// 1. 命中对抗：两边都应落到 `prototype::combat::Contest` 的默认公式
// ---------------------------------------------------------------------------

#[test]
fn hit_chance_matches_reference_implementation() {
    for accuracy in [0, 7, 15, 32, 60, 200] {
        for evasion in [0, 8, 18, 45, 200] {
            let content = ContentHit::chance(
                content::combat::contest::Accuracy::new(Value::from_int(accuracy)),
                content::combat::contest::Evasion::new(Value::from_int(evasion)),
            );
            let reference = RefHit::chance(Value::from_int(accuracy), Value::from_int(evasion));

            assert_eq!(
                content.milli(),
                reference.milli(),
                "命中率不一致：acc={accuracy} eva={evasion}"
            );
        }
    }
}

// ---------------------------------------------------------------------------
// 2. 伤害管线：暴击之后 → 护甲 → 抗性/穿透 → 平减
// ---------------------------------------------------------------------------

fn physical_damage_type() -> DamageTypeAsset {
    DamageTypeAsset {
        id: "physical".to_string(),
        name: "物理".to_string(),
        power_kind: PowerKind::Physical,
        resist_key: Some("physical".to_string()),
        environmental: false,
    }
}

/// 同一组输入分别走两条管线，返回 `(content, reference)` 的最终伤害。
fn compare_pipeline(
    base: i32,
    armor: i32,
    hardiness_percent: i32,
    armor_pen: i32,
    resist_percent: i32,
    penetration_percent: i32,
    reduction: i32,
) -> (i32, i32) {
    // --- content 侧 ---
    let attacker = ContentStats {
        armor_pen,
        crit_mult: 1.0,
        ..ContentStats::default()
    };
    let defender = ContentStats {
        armor,
        hardiness: hardiness_percent as f32 / 100.0,
        ..ContentStats::default()
    };
    let resistances = ContentResist::default().with("physical", resist_percent as f32 / 100.0);
    let penetrations = ContentPen::default().with("physical", penetration_percent as f32 / 100.0);
    let reductions = ContentReduction::default().with("physical", reduction);

    let outcome = damage_stages(
        base,
        true,
        false,
        true,
        Some(&attacker),
        Some(&defender),
        Some(&physical_damage_type()),
        Some(&resistances),
        Some(&penetrations),
        Some(&reductions),
        0.0,
        true,
    );

    // --- 参考实现侧 ---
    let ref_attacker = RefStats {
        accuracy: Value::from_int(100),
        armor_pen: Value::from_int(armor_pen),
        ..RefStats::default()
    };
    let ref_defender = RefStats {
        armor: Value::from_int(armor),
        hardiness: Factor::new(hardiness_percent),
        ..RefStats::default()
    };
    let ref_resist = RefResist::default().with_resist(RefKind::Physical, resist_percent);
    let ref_pen = RefPen::default().with(RefKind::Physical, Factor::new(penetration_percent));
    let ref_dr = RefReduction::default().with(RefKind::Physical, Value::from_int(reduction));

    let attack = Attack::new(Value::from_int(base), RefKind::Physical)
        .with_armor_pen(Value::from_int(armor_pen))
        .auto_hit();
    let ref_outcome = resolve_attack(
        &ref_attacker,
        &ref_defender,
        &attack,
        &ref_resist,
        &ref_pen,
        &ref_dr,
        &Affinity::default(),
        &mut rng(),
    );

    (outcome.amount, ref_outcome.dealt.to_int())
}

#[test]
fn armor_cap_matches_reference() {
    // 小伤害被 hardiness 封顶；大伤害被护甲平减。
    for (base, armor, hardiness) in [
        (10, 100, 50),
        (100, 30, 50),
        (100, 20, 30),
        (7, 5, 0),
        (200, 1000, 90),
    ] {
        let (content, reference) = compare_pipeline(base, armor, hardiness, 0, 0, 0, 0);
        assert_close(
            content,
            reference,
            "护甲",
            &format!("base={base} armor={armor} hardiness={hardiness}%"),
        );
    }
}

#[test]
fn resistance_cap_and_penetration_match_reference() {
    for (resist, pen) in [
        (0, 0),
        (30, 0),
        (70, 0),
        (90, 0),
        (70, 20),
        (0, 20),
        (50, 50),
    ] {
        let (content, reference) = compare_pipeline(100, 0, 0, 0, resist, pen, 0);
        assert_close(
            content,
            reference,
            "抗性",
            &format!("resist={resist}% pen={pen}%"),
        );
    }
}

#[test]
fn vulnerability_cap_matches_reference() {
    // 负抗性 = 易伤，上限 +50%。
    for resist in [-20, -50, -80] {
        let (content, reference) = compare_pipeline(100, 0, 0, 0, resist, 0, 0);
        assert_close(content, reference, "易伤", &format!("resist={resist}%"));
    }
}

#[test]
fn flat_reduction_matches_reference() {
    for reduction in [0, 5, 30, 500] {
        let (content, reference) = compare_pipeline(100, 0, 0, 0, 0, 0, reduction);
        assert_close(content, reference, "平减", &format!("dr={reduction}"));
    }
}

#[test]
fn full_stack_pipeline_matches_reference() {
    // 护甲 30（韧性 50%）→ 抗性 50% → 平减 10，与 combat-flows 的端到端断言同源。
    let (content, reference) = compare_pipeline(100, 30, 50, 0, 50, 0, 10);
    assert_close(content, reference, "完整管线", "100/30/50%/50%/10");
}

// ---------------------------------------------------------------------------
// 3. 强度对抗：效果豁免（Power vs Save）
// ---------------------------------------------------------------------------

#[test]
fn effect_save_check_matches_reference() {
    use combat_flows::effects::SaveCheck as RefSave;
    use content::combat::effect_runtime::SaveCheck as ContentSave;
    use prototype::combat::Potency;

    for power in [0, 10, 50, 100, 300] {
        for save in [0, 10, 50, 100, 300] {
            let content = ContentSave::factor(Value::from_int(power), Value::from_int(save));
            let reference = RefSave::factor(Value::from_int(power), Value::from_int(save));
            assert_eq!(
                content, reference,
                "效果豁免倍率不一致：power={power} save={save}"
            );
            assert_eq!(
                ContentSave::resisted(Value::from_int(power), Value::from_int(save)),
                RefSave::resisted(Value::from_int(power), Value::from_int(save)),
                "抵抗判定不一致：power={power} save={save}"
            );
        }
    }
}
