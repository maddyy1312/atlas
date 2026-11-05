# Game-data content opportunities

Reviewed 6 November 2026 against the installed original Subnautica and the current
Atlas source. These are proposed additions; no application behavior changed.

## Scope and evidence

Read-only static inspection used REA 6.5.0, ILSpy CLI 11.2 and the ILSpy MCP.
The assembly SHA-256 is
`457b7e6f6130d35827e097e6185fe9e74771ae405966c6425ab5cf8a9cee595d`.
REA identity evidence:
`ev_b5f765aa084829f2496bdb79c31aedc0e1389e88767117fa2063a65cbede6440`.
Private evidence is in `artefacts/content-review-2026-11-06/`: assembly identity,
type inventory, focused decompilations and selected imported prefab records.
Imported defaults were read from `/Volumes/SSD/data`, including the 515-type
encyclopedia prefab table. Those imports were not regenerated in this review;
validate their provenance against the current installation before implementation.
No game files were changed, and no live-game behavior was observed.

Existing food/garden, completion, progression, renewables, scanner, temperature,
base-power, blueprint and portal work was checked to avoid repeating older
suggestions. `FEATURE_CANDIDATES.md` is an older snapshot, not the current backlog.
Generic encyclopedia property rows are useful evidence but do not provide the
scenario comparisons proposed below.

## Prioritized additions

| Priority | Addition | Useful result | Readiness |
| --- | --- | --- | --- |
| 1 | Vehicle loadout planner | Choose modules, compare effective depth and energy/storage tradeoffs, send required recipes to Crafting | Strong depth evidence; validate equipment compatibility and extract complete module rules |
| 2 | Oxygen and dive planner | Compare tanks and rebreather at selected depths; calculate a user-selected return reserve | Strong consumption and tank evidence; extract player capacity and equipment activation rules |
| 3 | Base production and charging schedule | Predict filtered water/salt output, storage saturation, battery completion and changing power demand | Strong algorithms; extend existing energy model rather than add duplicate estimates |
| 4 | Cyclops operating comparison | Compare motor modes, silent running, noise and energy use | Algorithms found; authored mode arrays and accessory loads still required |
| 5 | Equipment protection guide | Explain which protection applies to heat, radiation, acid and other damage | Damage rules found; trace hazard sources and equipment predicates before numerical scenarios |
| 6 | Expedition checklist | Combine selected destination, vehicle, oxygen, food, power and crafting requirements | Integration proposal; depends on the earlier tools and explicit user assumptions |
| 7 | Water-recycling equipment in Food | Include equipped water-filtration suit output in trip supply estimates | Production formula found; resolve output prefab value and item-handling behavior |

## 1. Vehicle loadout planner

**Observed:** `CrushDamage` combines a prefab base depth with an extra depth.
`SeaMoth.OnUpgradeModuleChange` selects the largest installed depth increment,
not their sum. The imported Seamoth base is 200 m; its three VehicleHullModule
increments in the code are 100, 300 and 700 m, yielding 300/500/900 m.
`Exosuit` has separate depth mappings; its imported base is 900 m and
ExoHullModule1/2 add 400/800 m, yielding 1300/1700 m. Other enum mappings also
exist: their presence does not prove those modules are obtainable or compatible.
`Vehicle.ConsumeEngineEnergy`, `SeaMoth.Update`, `Exosuit` and
`Vehicle.UpdateEnergyRecharge` expose engine demand, use-dependent demand and
docking recharge. Both imported vehicle records specify oxygen replenishment.

**Proposed:** A loadout editor with valid slots, effective maximum depth, recipe
costs, unlocked/locked modules and optional saved equipment. Link chosen build
materials to the existing crafting calculator. Start with Seamoth/Prawn depth
and compatibility, then extend energy and storage.

**Remaining:** Export compatibility, slot counts, storage sizes and all module
stacking rules as typed data. Distinguish obtainable content from obsolete/debug
enum values. Resolve saved module containers explicitly; current inventory
aggregation alone does not establish equipped module state. Do not convert
acceleration/force defaults directly into a guaranteed travel speed or range.

## 2. Oxygen and dive planner

**Observed:** `Player.GetDepthClass`, `GetBreathPeriod` and
`GetOxygenPerBreath` define depth-dependent breathing. In normal unsupported
swimming without a rebreather, consumption multipliers are 1 below the first
threshold, 1.5 strictly deeper than 100 m and 2 strictly deeper than 200 m.
Rebreather and piloting conditions change these branches. `OxygenManager`
aggregates breathable sources, rather than every oxygen item in inventory.
Imported tank capacities are 30 (Tank), 90 (DoubleTank/PlasteelTank), and
180 (HighCapacityTank); these are tank contributions, not total player capacity.

**Proposed:** Compare tank/rebreather combinations, show oxygen consumption for
an explicitly chosen depth profile, and reserve a user-selected amount for the
return. Integrate with destinations and Food for an expedition plan.

**Remaining:** Extract player oxygen capacity, `Oxygen.IsBreathable`, tank/equipment
activation, replenishment and movement effects. Model each depth segment and
mode separately. Do not count unequipped spare tanks as continuously available,
or present straight-line distance estimates as a navigable cave route.

## 3. Base production and charging schedule

**Observed:** `FiltrationMachine.TryFilterWater/Salt` starts cycles of 840/420
scaled game seconds. Water and salt timers progress together, subject to power,
construction state, environment and output storage. `UpdateFiltering` consumes
0.85 energy per scaled one-second update while a timer is running. Storage caps
and atmospheric scalars are fields; code defaults alone do not establish all
prefab values. Timers are serialized.

`Charger.Update` calculates requested energy from each battery's capacity and
chargeSpeed, then shares consumed energy across charging batteries. Imported
rates are 0.0015 for BatteryCharger and 0.0025 for PowerCellCharger, differing
from the base class's 0.005 initializer. An isolated empty battery with sufficient
power therefore takes approximately 667 or 400 game seconds respectively.
Mixed capacities require the actual sharing algorithm, not independent timers.
`Vehicle.UpdateEnergyRecharge` provides a separate docking rule and delay.

**Proposed:** A production timeline: water/salt quantities, time until storage
fills, time to desired charge, and resulting generator/storage demand. Allow
manual initial values first, saved values once decoding is validated.

**Existing overlap:** `base_planner_energy.rs` already models filtration and
charger demand. Its charger assumption is a full set of partially discharged
standard cells. Extend that model with state and completion events; keep its
assumptions visible until actual contents are supplied.

**Remaining:** Extract authored filtration settings, initial battery charge,
slots, loaded contents and game-clock scaling. Verify power starvation and
mixed-capacity charging against controlled fixtures. Saved timers describe the
snapshot; wall-clock time after saving is not live production progress.

## 4. Cyclops operating comparison

**Observed:** `CyclopsMotorMode` indexes serialized speed, noise and power arrays
for Slow/Standard/Flank. `SubControl` uses throttle magnitude, selected mode power
and the sub's power rating. `CyclopsNoiseManager` returns zero engine noise with
the engine off, halves its scalar for silent running and halves reported noise
again when throttle is not applied.

**Proposed:** Compare operating settings, estimate energy usage for an explicit
operating duration, and explain noise tradeoffs. Connect module recipe costs and
saved power-cell charge where available.

**Remaining:** Recover the actual Cyclops prefab arrays, power-rating upgrades,
silent-running consumption, shields/sonar and other loads. Trace creature sensing
before translating a noise scalar into detection distance. This review does not
establish a safe radius or a universal travel range.

## 5. Equipment protection guide

**Observed:** `DamageSystem.CalculateDamage` treats damage types separately.
Its player reinforced-equipment branch adds 0.4 for suit and 0.12 for gloves,
then reduces damage by that fraction, excluding Radiation and Starve. Other
modifiers and damage-type branches run too. Acid immunity includes Exosuit and
Cyclops explicitly. `TemperatureDamage` exposes temperature thresholds and
separate lava behavior; the imported Seamoth record has a 70 C threshold.

**Proposed:** A comparison beside encyclopedia and map hazards explaining
protection, exclusions and why a suit/vehicle is suitable for a chosen hazard.

**Remaining:** Trace `HasReinforcedSuit/Gloves`, radiation protection, heat
threshold adjustments, damage modifiers and actual hazard volumes. Do not apply
a single percentage to every hazard or infer brine locations from immune types.
A generic damage property is not a complete combat simulation.

## 6. Expedition checklist

**Inference/design:** Existing destination, food, unlock, crafting and stock data
can be combined with the first three additions into one editable trip checklist:
required depth, chosen vehicle modules, oxygen reserve, food/water, charged cells
and missing materials. This is a workflow proposal, not a hidden game system.

Start with a destination and manually chosen duration/depth profile. Only add
route calculation after validating traversable terrain, cave entrances, vehicle
clearance and connections. Preserve probability/unknown labels for resource
slots and do not mark an expedition safe solely from straight-line geometry.

## 7. Water-recycling equipment in Food

**Observed:** `Stillsuit.IEquippable.UpdateEquipped` accumulates captured water
at `(100 / 1800) * 0.75` units per second while survival is required and stats
are not frozen. It creates the configured output when the accumulator reaches
that output's waterValue; `waterCaptured` is serialized.

**Proposed:** An equipped-suit option in Food showing expected output count and
remaining carried water requirements, with the output's food/water effects.

**Remaining:** Resolve the actual output prefab and value, equipment availability,
clock behavior and forced-pickup behavior. Account for any adverse food value;
do not reduce trip supplies using a continuous yield when output is discrete.

## Recommended implementation sequence

1. Extract versioned vehicle/oxygen rules; add loadout and oxygen comparisons with
   fixtures for threshold boundaries, strongest-module selection and missing data.
2. Extend base energy simulation with finite charging and filtration schedules;
   check mixed batteries, storage saturation and loss of power.
3. Add Cyclops and protection comparisons after recovering their remaining prefab
   and equipment rules.
4. Combine the tools into expedition planning; fold water recycling into Food.

No new download or service was needed for this pass. Existing ILSpy, REA and
imported prefab tables were sufficient. AssetStudio remains useful for the
identified missing serialized settings, but a broad model/texture export would
not answer those questions and was not performed.
