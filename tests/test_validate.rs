use std::collections::HashMap;
use std::fs::File;
use std::iter::repeat_n;

use eve_fit_os::calculate::item::{
    Attribute, EffectCategory, FighterAbility, Item, ItemID, Slot, SlotType,
};
use eve_fit_os::calculate::{DamageProfile, Ship, calculate};
use eve_fit_os::fit::{
    FitContainer, ItemDrone, ItemFighter, ItemFit, ItemModule, ItemSlot, ItemSlotType,
    ItemState,
};
use eve_fit_os::protobuf::Database;
use eve_fit_os::validate::{
    FighterSquadron, ValidationErrorKey, ValidationIssue, ValidationIssueKind,
    ValidationSlotType, ValidationState, validate_fit,
};

const SHIP_RIFTER: i32 = 587; // 41 MW powergrid, 130 tf CPU, 400 calibration
const SHIP_ARBITRATOR: i32 = 628; // 695 MW, 370 tf, 150 m3 drone bay, 50 Mbit/s bandwidth
const SHIP_CARRIER: i32 = 23919; // 5 fighter tubes, 3 light / 0 support / 4 heavy slots
const SHIP_APOSTLE: i32 = 37604; // Force Auxiliary with capacitor booster group limits
const MODULE_HEAVY_LAUNCHER: i32 = 1877; // 77 MW, 39 tf
const MODULE_PASSIVE: i32 = 2048; // online-only module (no capacitor need), maxGroupFitted = 1
const MODULE_ACTIVE_LIMIT: i32 = 434; // group 46, maxGroupActive = 1
const MODULE_COMMAND_BURST: i32 = 42526; // group 1770, maxGroupOnline/Active = 1
const MODULE_CAPACITOR_BOOSTER: i32 = 41491; // group 76, base maxGroupOnline = 10
const RIG_SMALL: i32 = 31788; // 50 calibration
const DRONE_HOBGOBLIN: i32 = 2456; // 5 Mbit/s, 5 m3
const FIGHTER_LIGHT: i32 = 40556; // group 1652 (light fighter)

const GROUP_ACTIVE_LIMIT: i32 = 46;
const GROUP_COMMAND_BURST: i32 = 1770;
const GROUP_CAPACITOR_BOOSTER: i32 = 76;
const ATTR_MAX_ONLINE: i32 = 978;
const ATTR_MAX_FITTED: i32 = 1544;

fn skills() -> HashMap<i32, u8> {
    let rdr = File::open(concat!(env!("CARGO_MANIFEST_DIR"), "/skills.json")).unwrap();
    serde_json::from_reader(rdr).unwrap()
}

fn info() -> Database {
    Database::init_from_root(concat!(env!("CARGO_MANIFEST_DIR"), "/data/out/pb2"))
        .unwrap()
}

fn base_fit(ship_type_id: i32) -> ItemFit {
    ItemFit {
        fighters: vec![],
        damage_profile: DamageProfile::default(),
        security_status: 0.0,
        ship_type_id,
        modules: vec![],
        drones: vec![],
        implants: vec![],
        boosters: vec![],
        system_buffs: vec![],
    }
}

fn module(
    type_id: i32,
    slot_type: ItemSlotType,
    index: i32,
    state: ItemState,
) -> ItemModule {
    ItemModule {
        item_id: ItemID::Item(type_id),
        slot: ItemSlot { slot_type, index },
        state,
        charge: None,
        damage_turns: 0,
    }
}

fn repeated_modules(
    ship_type_id: i32,
    type_id: i32,
    slot_type: ItemSlotType,
    state: ItemState,
    count: usize,
) -> ItemFit {
    let mut fit = base_fit(ship_type_id);
    fit.modules = (0..count)
        .map(|index| module(type_id, slot_type, index as i32, state))
        .collect();
    fit
}

fn validate(fit: ItemFit) -> Vec<ValidationIssue> {
    let container = FitContainer::new(fit, skills(), Default::default());
    let info = info();
    let ship = calculate(&container, &info);
    validate_fit(&container, &ship, &info)
}

fn errors(issues: &[ValidationIssue]) -> Vec<&ValidationErrorKey> {
    issues
        .iter()
        .filter_map(|issue| match &issue.kind {
            ValidationIssueKind::Error(key) => Some(key),
            _ => None,
        })
        .collect()
}

fn conflicts(
    issues: &[ValidationIssue],
) -> Vec<(ValidationSlotType, Option<i32>, i32)> {
    issues
        .iter()
        .filter_map(|issue| match &issue.kind {
            ValidationIssueKind::Error(ValidationErrorKey::ConflictItem {
                group_id,
            }) => Some((issue.slot_type, issue.index, *group_id)),
            _ => None,
        })
        .collect()
}

fn expected_conflicts(
    slot_type: ValidationSlotType,
    group_id: i32,
    count: usize,
) -> Vec<(ValidationSlotType, Option<i32>, i32)> {
    (0..count)
        .map(|index| (slot_type, Some(index as i32), group_id))
        .collect()
}

#[test]
fn test_validate_powergrid_exceeded() {
    let mut fit = base_fit(SHIP_RIFTER);
    fit.modules.push(module(
        MODULE_HEAVY_LAUNCHER,
        ItemSlotType::High,
        0,
        ItemState::Active,
    ));

    let issues = validate(fit);
    let errors = errors(&issues);

    assert!(
        errors.iter().any(|key| matches!(
            key,
            ValidationErrorKey::PowergridExceeded { expected, actual }
                if (*expected - 51.25).abs() < 1e-6 && (*actual - 69.3).abs() < 1e-6
        )),
        "expected PowergridExceeded, got {issues:?}"
    );
    assert!(
        !errors
            .iter()
            .any(|key| matches!(key, ValidationErrorKey::CpuExceeded { .. })),
        "unexpected CpuExceeded, got {issues:?}"
    );
    assert!(
        issues
            .iter()
            .any(|issue| issue.slot_type == ValidationSlotType::Ship
                && issue.index.is_none()),
        "resource issues must be ship-level, got {issues:?}"
    );
}

#[test]
fn test_validate_cpu_exceeded() {
    let mut fit = base_fit(SHIP_RIFTER);
    for index in 0..6 {
        fit.modules.push(module(
            MODULE_HEAVY_LAUNCHER,
            ItemSlotType::High,
            index,
            ItemState::Active,
        ));
    }

    let issues = validate(fit);
    let errors = errors(&issues);

    assert!(
        errors.iter().any(|key| matches!(
            key,
            ValidationErrorKey::CpuExceeded { expected, actual }
                if (*expected - 162.5).abs() < 1e-6 && (*actual - 175.5).abs() < 1e-6
        )),
        "expected CpuExceeded, got {issues:?}"
    );
    assert!(
        errors
            .iter()
            .any(|key| matches!(key, ValidationErrorKey::PowergridExceeded { .. })),
        "expected PowergridExceeded, got {issues:?}"
    );
}

#[test]
fn test_validate_calibration_exceeded() {
    let mut fit = base_fit(SHIP_RIFTER);
    for index in 0..9 {
        fit.modules.push(module(
            RIG_SMALL,
            ItemSlotType::Rig,
            index,
            ItemState::Online,
        ));
    }

    let issues = validate(fit);
    let errors = errors(&issues);

    assert!(
        errors.iter().any(|key| matches!(
            key,
            ValidationErrorKey::CalibrationExceeded { expected, actual }
                if (*expected - 400.0).abs() < 1e-6 && (*actual - 450.0).abs() < 1e-6
        )),
        "expected CalibrationExceeded, got {issues:?}"
    );
}

#[test]
fn test_validate_drone_bandwidth_and_active_count() {
    let mut fit = base_fit(SHIP_ARBITRATOR);
    fit.drones = repeat_n(
        ItemDrone {
            item_id: ItemID::Item(DRONE_HOBGOBLIN),
            group_id: 10,
            state: ItemState::Active,
        },
        11,
    )
    .collect();

    let issues = validate(fit);
    let errors = errors(&issues);

    assert!(
        errors.iter().any(|key| matches!(
            key,
            ValidationErrorKey::DroneBandwidthExceeded { expected, actual }
                if (*expected - 50.0).abs() < 1e-6 && (*actual - 55.0).abs() < 1e-6
        )),
        "expected DroneBandwidthExceeded, got {issues:?}"
    );
    assert!(
        errors.iter().any(|key| matches!(
            key,
            ValidationErrorKey::TooManyActiveDrones { actual, .. } if *actual == 11
        )),
        "expected TooManyActiveDrones, got {issues:?}"
    );
    assert!(
        issues
            .iter()
            .filter(|issue| {
                matches!(
                    issue.kind,
                    ValidationIssueKind::Error(
                        ValidationErrorKey::DroneBandwidthExceeded { .. }
                            | ValidationErrorKey::TooManyActiveDrones { .. }
                    )
                )
            })
            .all(|issue| issue.slot_type == ValidationSlotType::Drone
                && issue.index.is_none()),
        "drone capacity issues must be drone-section-level, got {issues:?}"
    );
}

#[test]
fn test_validate_drone_bay_exceeded() {
    let mut fit = base_fit(SHIP_ARBITRATOR);
    fit.drones = repeat_n(
        ItemDrone {
            item_id: ItemID::Item(DRONE_HOBGOBLIN),
            group_id: 10,
            state: ItemState::Passive,
        },
        31,
    )
    .collect();

    let issues = validate(fit);
    let errors = errors(&issues);

    assert!(
        errors.iter().any(|key| matches!(
            key,
            ValidationErrorKey::DroneBayExceeded { expected, actual }
                if (*expected - 150.0).abs() < 1e-6 && (*actual - 155.0).abs() < 1e-6
        )),
        "expected DroneBayExceeded, got {issues:?}"
    );
    assert!(
        !errors.iter().any(|key| matches!(
            key,
            ValidationErrorKey::DroneBandwidthExceeded { .. }
        )),
        "passive drones must not consume bandwidth, got {issues:?}"
    );
}

#[test]
fn test_validate_fighter_tubes_exceeded() {
    let mut fit = base_fit(SHIP_CARRIER);
    fit.fighters = (0..6)
        .map(|group_id| ItemFighter {
            type_id: FIGHTER_LIGHT,
            group_id,
            ability: FighterAbility::ATTACK_MISSILE | FighterAbility::MISSILES,
        })
        .collect();

    let issues = validate(fit);
    let errors = errors(&issues);

    assert!(
        errors.iter().any(|key| matches!(
            key,
            ValidationErrorKey::TooMuchFighterTube { expected, actual }
                if *expected == 5 && *actual == 6
        )),
        "expected TooMuchFighterTube, got {issues:?}"
    );
    assert!(
        errors.iter().any(|key| matches!(
            key,
            ValidationErrorKey::TooMuchFighterSquadron { category, expected, actual }
                if *category == FighterSquadron::Light && *expected == 3 && *actual == 6
        )),
        "expected TooMuchFighterSquadron(Light), got {issues:?}"
    );
}

#[test]
fn test_validate_fighter_squadron_uses_single_tube() {
    let mut fit = base_fit(SHIP_CARRIER);
    fit.fighters = repeat_n(
        ItemFighter {
            type_id: FIGHTER_LIGHT,
            group_id: 0,
            ability: FighterAbility::ATTACK_MISSILE | FighterAbility::MISSILES,
        },
        6,
    )
    .collect();

    let issues = validate(fit);
    let errors = errors(&issues);

    assert!(
        !errors.iter().any(|key| matches!(
            key,
            ValidationErrorKey::TooMuchFighterTube { .. }
                | ValidationErrorKey::TooMuchFighterSquadron { .. }
        )),
        "a single squadron of 6 fighters must use 1 tube, got {issues:?}"
    );
}

#[test]
fn test_validate_state_exceeds_max() {
    let mut fit = base_fit(SHIP_ARBITRATOR);
    fit.modules.push(module(
        MODULE_PASSIVE,
        ItemSlotType::Low,
        0,
        ItemState::Active,
    ));

    let issues = validate(fit);

    assert!(
        issues.iter().any(|issue| {
            issue.slot_type == ValidationSlotType::Low
                && issue.index == Some(0)
                && matches!(
                    &issue.kind,
                    ValidationIssueKind::Error(ValidationErrorKey::StateExceedsMax {
                        state: ValidationState::Active,
                        max_state: ValidationState::Online,
                    })
                )
        }),
        "expected StateExceedsMax(Active > Online) on low slot 0, got {issues:?}"
    );
}

#[test]
fn test_validate_fitted_group_limit() {
    let single = validate(repeated_modules(
        SHIP_ARBITRATOR,
        MODULE_PASSIVE,
        ItemSlotType::Low,
        ItemState::Passive,
        1,
    ));
    assert!(conflicts(&single).is_empty(), "got {single:?}");

    let pair = validate(repeated_modules(
        SHIP_ARBITRATOR,
        MODULE_PASSIVE,
        ItemSlotType::Low,
        ItemState::Passive,
        2,
    ));
    assert_eq!(
        conflicts(&pair),
        expected_conflicts(ValidationSlotType::Low, 60, 2),
        "two fitted Damage Controls must conflict even while passive: {pair:?}"
    );
}

#[test]
fn test_validate_online_group_limit_covers_online_active_and_overload() {
    let passive = validate(repeated_modules(
        SHIP_ARBITRATOR,
        MODULE_COMMAND_BURST,
        ItemSlotType::High,
        ItemState::Passive,
        2,
    ));
    assert!(
        conflicts(&passive).is_empty(),
        "passive modules must not consume online group slots: {passive:?}"
    );

    for state in [ItemState::Online, ItemState::Active, ItemState::Overload] {
        let issues = validate(repeated_modules(
            SHIP_ARBITRATOR,
            MODULE_COMMAND_BURST,
            ItemSlotType::High,
            state,
            2,
        ));
        assert_eq!(
            conflicts(&issues),
            expected_conflicts(ValidationSlotType::High, GROUP_COMMAND_BURST, 2),
            "state {state:?} must produce one deduplicated conflict per module: {issues:?}"
        );
    }
}

#[test]
fn test_validate_online_group_limit_uses_passive_group_members_for_minimum() {
    let mut fit = base_fit(SHIP_ARBITRATOR);
    for (index, state) in [ItemState::Passive, ItemState::Online, ItemState::Online]
        .into_iter()
        .enumerate()
    {
        fit.modules.push(module(
            MODULE_COMMAND_BURST,
            ItemSlotType::High,
            index as i32,
            state,
        ));
    }

    let container = FitContainer::new(fit, skills(), Default::default());
    let info = info();
    let mut ship = Ship::new(SHIP_ARBITRATOR);
    ship.modules = container
        .fit
        .modules
        .iter()
        .map(|module| {
            let mut item = Item::new_module(
                module.item_id,
                Slot {
                    slot_type: SlotType::High,
                    index: Some(module.slot.index),
                },
                None,
                module.state.into(),
            );
            item.max_state = EffectCategory::Overload;
            item
        })
        .collect();
    // A passive group member imposes the lowest limit. The second online
    // module deliberately has a higher limit and the third has none, so both
    // must still count toward the group's shared online restriction.
    ship.modules[0]
        .attributes
        .insert(ATTR_MAX_ONLINE, Attribute::new_base(1.0));
    ship.modules[1]
        .attributes
        .insert(ATTR_MAX_ONLINE, Attribute::new_base(2.0));

    let issues = validate_fit(&container, &ship, &info);
    assert_eq!(
        conflicts(&issues),
        vec![
            (ValidationSlotType::High, Some(1), GROUP_COMMAND_BURST),
            (ValidationSlotType::High, Some(2), GROUP_COMMAND_BURST),
        ],
        "online validation must use the passive member's lower group limit: {issues:?}"
    );
}

#[test]
fn test_validate_active_group_limit_remains_supported() {
    let online = validate(repeated_modules(
        SHIP_ARBITRATOR,
        MODULE_ACTIVE_LIMIT,
        ItemSlotType::Medium,
        ItemState::Online,
        2,
    ));
    assert!(
        conflicts(&online).is_empty(),
        "online state alone must not trigger maxGroupActive: {online:?}"
    );

    let active = validate(repeated_modules(
        SHIP_ARBITRATOR,
        MODULE_ACTIVE_LIMIT,
        ItemSlotType::Medium,
        ItemState::Active,
        2,
    ));
    assert_eq!(
        conflicts(&active),
        expected_conflicts(ValidationSlotType::Medium, GROUP_ACTIVE_LIMIT, 2),
        "existing maxGroupActive validation regressed: {active:?}"
    );
}

#[test]
fn test_validate_fax_capacitor_booster_group_limits() {
    for state in [
        ItemState::Passive,
        ItemState::Online,
        ItemState::Active,
        ItemState::Overload,
    ] {
        let single = validate(repeated_modules(
            SHIP_APOSTLE,
            MODULE_CAPACITOR_BOOSTER,
            ItemSlotType::Medium,
            state,
            1,
        ));
        assert!(
            conflicts(&single).is_empty(),
            "one {state:?} booster must be legal: {single:?}"
        );

        let fit = repeated_modules(
            SHIP_APOSTLE,
            MODULE_CAPACITOR_BOOSTER,
            ItemSlotType::Medium,
            state,
            2,
        );
        let container = FitContainer::new(fit, skills(), Default::default());
        let info = info();
        let ship = calculate(&container, &info);
        if state == ItemState::Active {
            for module in &ship.modules {
                for attribute_id in [ATTR_MAX_ONLINE, ATTR_MAX_FITTED] {
                    let attribute = module.attributes.get(&attribute_id).unwrap();
                    assert_eq!(
                        attribute.value,
                        Some(1.0),
                        "FAX role must calculate attribute {attribute_id} to 1"
                    );
                }
            }
        }
        let issues = validate_fit(&container, &ship, &info);
        assert_eq!(
            conflicts(&issues),
            expected_conflicts(ValidationSlotType::Medium, GROUP_CAPACITOR_BOOSTER, 2),
            "two {state:?} FAX boosters must produce one conflict per slot: {issues:?}"
        );
    }

    let non_fax = validate(repeated_modules(
        SHIP_RIFTER,
        MODULE_CAPACITOR_BOOSTER,
        ItemSlotType::Medium,
        ItemState::Active,
        2,
    ));
    assert!(
        conflicts(&non_fax).is_empty(),
        "the FAX role restriction must not leak to other hulls: {non_fax:?}"
    );
}

/// Serenity's large compressors restrict fitting via `canFitShipType1`
/// (attribute 1302 = Orca) plus the Serenity-only `canFitShipType20`
/// (attribute 5405 = Cachalot). The engine must honor the extended
/// `canFitShipType*` attribute IDs. Serenity data is not available to this
/// crate's tests, so the dogma entries are synthesized from the real FSD
/// values. See Embers-of-the-Fire/eve-fit-assistant#566.
#[test]
fn test_validate_fit_targets_serenity_extended_attributes() {
    use eve_fit_os::protobuf::efos;

    const SHIP_CACHALOT: i32 = 91901; // Serenity-only industrial command ship
    const SHIP_ORCA: i32 = 28606;
    const SHIP_VENTURE: i32 = 32880;
    const MODULE_LARGE_COMPRESSOR: i32 = 62625; // Large Asteroid Ore Compressor I
    const ATTR_CAN_FIT_SHIP_TYPE_1: i32 = 1302;
    const ATTR_CAN_FIT_SHIP_TYPE_20: i32 = 5405; // Serenity-only

    let synthetic_info = || {
        let types = efos::Types {
            entries: [
                (SHIP_CACHALOT, 941, 6),
                (SHIP_ORCA, 941, 6),
                (SHIP_VENTURE, 25, 6),
                (MODULE_LARGE_COMPRESSOR, 1733, 7),
            ]
            .into_iter()
            .map(|(type_id, group_id, category_id)| {
                (
                    type_id,
                    efos::types::Type {
                        group_id,
                        category_id,
                        capacity: None,
                        mass: None,
                        radius: None,
                        volume: None,
                    },
                )
            })
            .collect(),
        };
        let type_dogma = efos::TypeDogma {
            entries: [(
                MODULE_LARGE_COMPRESSOR,
                efos::type_dogma::TypeDogmaEntry {
                    dogma_attributes: vec![
                        efos::type_dogma::type_dogma_entry::DogmaAttributes {
                            attribute_id: ATTR_CAN_FIT_SHIP_TYPE_1,
                            value: SHIP_ORCA as f64,
                        },
                        efos::type_dogma::type_dogma_entry::DogmaAttributes {
                            attribute_id: ATTR_CAN_FIT_SHIP_TYPE_20,
                            value: SHIP_CACHALOT as f64,
                        },
                    ],
                    dogma_effects: vec![],
                },
            )]
            .into_iter()
            .collect(),
        };
        let dogma_attributes = efos::DogmaAttributes {
            entries: [ATTR_CAN_FIT_SHIP_TYPE_1, ATTR_CAN_FIT_SHIP_TYPE_20]
                .into_iter()
                .map(|attribute_id| {
                    (
                        attribute_id,
                        efos::dogma_attributes::DogmaAttribute {
                            published: false,
                            default_value: 0.0,
                            high_is_good: true,
                            stackable: true,
                            name: format!("canFitShipType attr {attribute_id}"),
                        },
                    )
                })
                .collect(),
        };
        Database::init_from_protobuf(
            dogma_attributes,
            efos::DogmaEffects::default(),
            type_dogma,
            types,
            efos::BuffCollections::default(),
        )
    };

    let validate_with = |fit: ItemFit, info: &Database| {
        let container = FitContainer::new(fit, HashMap::new(), Default::default());
        let ship = calculate(&container, info);
        validate_fit(&container, &ship, info)
    };
    let incompatible_types = |issues: &[ValidationIssue]| {
        issues.iter().find_map(|issue| match &issue.kind {
            ValidationIssueKind::Error(ValidationErrorKey::IncompatibleShipType {
                expected,
            }) => Some(expected.clone()),
            _ => None,
        })
    };

    let info = synthetic_info();

    // Cachalot (matched only via the Serenity-only attribute 5405): no error.
    let mut fit = base_fit(SHIP_CACHALOT);
    fit.modules.push(module(
        MODULE_LARGE_COMPRESSOR,
        ItemSlotType::High,
        0,
        ItemState::Passive,
    ));
    let issues = validate_with(fit, &info);
    assert!(
        errors(&issues).is_empty(),
        "Cachalot must accept the large compressor, got {issues:?}"
    );

    // Orca (matched via the classic attribute 1302): no error.
    let mut fit = base_fit(SHIP_ORCA);
    fit.modules.push(module(
        MODULE_LARGE_COMPRESSOR,
        ItemSlotType::High,
        0,
        ItemState::Passive,
    ));
    let issues = validate_with(fit, &info);
    assert!(
        errors(&issues).is_empty(),
        "Orca must accept the large compressor, got {issues:?}"
    );

    // Any other hull: still rejected, listing both allowed ship types.
    let mut fit = base_fit(SHIP_VENTURE);
    fit.modules.push(module(
        MODULE_LARGE_COMPRESSOR,
        ItemSlotType::High,
        0,
        ItemState::Passive,
    ));
    let issues = validate_with(fit, &info);
    assert_eq!(
        incompatible_types(&issues),
        Some(vec![SHIP_ORCA, SHIP_CACHALOT]),
        "other hulls must be rejected with both expected ship types, got {issues:?}"
    );
}

#[test]
fn test_validate_legal_fit_has_no_capacity_issues() {
    let mut fit = base_fit(SHIP_ARBITRATOR);
    for index in 0..3 {
        fit.modules.push(module(
            MODULE_HEAVY_LAUNCHER,
            ItemSlotType::High,
            index,
            ItemState::Active,
        ));
    }
    fit.drones = repeat_n(
        ItemDrone {
            item_id: ItemID::Item(DRONE_HOBGOBLIN),
            group_id: 10,
            state: ItemState::Passive,
        },
        5,
    )
    .collect();

    let issues = validate(fit);
    let errors = errors(&issues);

    assert!(
        !errors.iter().any(|key| matches!(
            key,
            ValidationErrorKey::PowergridExceeded { .. }
                | ValidationErrorKey::CpuExceeded { .. }
                | ValidationErrorKey::CalibrationExceeded { .. }
                | ValidationErrorKey::DroneBandwidthExceeded { .. }
                | ValidationErrorKey::DroneBayExceeded { .. }
                | ValidationErrorKey::TooManyActiveDrones { .. }
                | ValidationErrorKey::TooMuchFighterTube { .. }
                | ValidationErrorKey::TooMuchFighterSquadron { .. }
                | ValidationErrorKey::StateExceedsMax { .. }
        )),
        "legal fit must not produce capacity/state errors, got {issues:?}"
    );
}
