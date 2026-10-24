# Candidates supported by the installed game

Reviewed 24 October 2026 using the local `Assembly-CSharp.dll`, the game's
`prefabs.db`, existing extracted world metadata, and the example save. No web
maps or community datasets were used. These are proposals, not enabled features.

## Most useful next additions

| Candidate | Evidence in game files | Proposed Atlas view | Work still needed |
| --- | --- | --- | --- |
| Alien portal network | `PrecursorTeleporter` has a portal identifier, destination position/angle, and always-on flag. `TeleporterManager.activeTeleporters` is serialized. Both components occur in the example save. | Connected entrance/destination markers, cross-layer navigation, and activation status from a save. | Extract every authored portal instance and its parent transform; do not treat each matching prefab/FX asset as a distinct portal. |
| Scanner Room coverage | `MapRoomFunctionality.UpdateScanRangeAndInterval` computes range from installed upgrades: 300 m plus 50 m each, capped at 500 m. Active scan type and number of scanned nodes are serialized. | Coverage spheres projected onto the current layer, upgrade planning, and inspection of saved scanners. | Resolve constructed scanner rooms and upgrade containers. The example save has no Scanner Room component, so another save or a synthetic fixture is needed. Offline coverage cannot guarantee which resources the live game has discovered. |
| Temperature / thermal power | `WaterTemperatureSimulation.GetTemperature` combines biome temperature, depth/time curves, noise, and nearby heat targets. `ThermalPlant.AddPower` uses temperature; saved thermal plants retain their recorded temperature. | Temperature slices, thermal-generator estimates, and saved-generator readings. | Export biome settings, curves and heat targets before labeling any raster accurate. Account for the plant's retained maximum sampled temperature; a fresh location estimate differs from a saved reading. |
| Solar / base-power planning | `SolarPanel` uses a serialized depth curve, biome sunlight, and local daylight. Its code default for maximum depth is 200 m. | A depth/time-aware solar estimate alongside thermal power in a base-planning panel. | Extract prefab curves and configured values. Treat code defaults as defaults, not proof of every instance's settings. |
| Acidic brine hazards | `AcidicBrineDamageTrigger` uses a transformed BoxCollider and immunity checks. `AcidicBrineDamage` applies acid damage on a repeating timer. | A depth-aware brine-volume overlay and protection information. | Locate actual scene/prefab trigger instances and reconstruct their transformed bounds; the code alone does not establish their locations. |
| Alien tablet requirements | `PrecursorKeyTerminal.acceptKeyType` defines the accepted tablet, and serialized `slotted` records whether it was inserted. | Required tablet beside each terminal, with completed/locked state from loaded save evidence. | Extract terminal instances inside alien facilities and link their parent door groups. An enum value existing in code does not prove that color is used by an authored terminal. |
| Farming tracker | `GrowingPlant` has a serialized growth duration, indoor/outdoor curves, plant TechType, and progress relative to the game clock. Planter prefabs exist in the catalog. | A Farming section with plant reference data and, where recoverable, growth progress and remaining time. | Follow seed/planter serialization to establish what timing evidence persists. The example save contains no plants; elapsed time must not be fabricated from an absent field. |
| Void encounter information | `VoidGhostLeviathansSpawner` checks the void biome and uses delays, a maximum count, and player-relative randomized spawn positions. | Void-region information with spawn rules, rather than fixed leviathan dots. | Verify serialized overrides and distinguish dynamic encounters from authored creature locations. No static coordinate list can describe these spawns faithfully. |

Suggested order: **portal network**, **Scanner Room coverage**, then **temperature
and base-power planning**. These offer new information rather than duplicating
existing object markers. Brine and terminal detail would make useful additional
map overlays/categories after their actual scene instances have been recovered.

## Evidence and limits

The reviewed assembly SHA-256 is recorded in the local review evidence's
`catalog-evidence.json`. Decompiled references and that catalog summary are kept
outside the distribution source in `atlas-local-artifacts/feature-review/`;
game source/assets are not included in the distribution.

The example save confirms the portal components, but does not contain constructed
scanners, solar/thermal plants, growing plants, or tablet terminals. A missing
component in this particular save is not evidence that the game lacks it. Exact
map geometry for the proposed additions has not yet been extracted or validated.
