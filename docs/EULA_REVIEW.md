# Original Subnautica: storefront terms review

Reviewed **29 October 2026**. This is an engineering due-diligence record, not
legal advice or authorization from a rights holder. It concerns the original
Subnautica; the separate Subnautica 2 EULA is not treated as its license.
Atlas currently imports the supported desktop managed-Unity installation only.
Console and mobile terms below are additional context, not support for importing
those editions. Terms can vary by country, purchase date, edition and installation.

## Desktop stores

| Store | Primary sources and provisions | Finding and limits |
|---|---|---|
| Steam | [Original game's listing](https://store.steampowered.com/app/264710/Subnautica/); [Steam Subscriber Agreement](https://store.steampowered.com/subscriber_agreement/), §2.F–G | §2.G restricts copying, reverse engineering, source derivation, decompilation, modification and derivative works, subject to the agreement, applicable subscription terms and exceptions required by applicable law. Rights remain with Valve/licensors. A separate original-game publisher EULA was not linked on the public listing inspected; the guessed original-game EULA endpoint was inaccessible. This does not establish that no additional terms exist. |
| Epic Games Store | [Original game's listing](https://store.epicgames.com/p/subnautica); [Epic Games Store EULA](https://legal.epicgames.com/store/eula), §§1, 2(e), 4 | §2(e) restricts reverse engineering, decompilation and derivative works. Additional software-specific terms may apply. Mod support is subject to rights-holder permission and other applicable terms; it is not general permission for Atlas extraction or redistribution. No separate original-game publisher EULA was verified from this public listing. |
| Microsoft Store / Xbox PC | [Original game's listing](https://www.xbox.com/en-US/games/store/subnautica/BX3S1Q5DVHRD); [Store Terms of Sale](https://www.microsoft.com/en-us/store/b/terms-of-sale), §12; [Microsoft Services Agreement / Standard Application License Terms](https://www.microsoft.com/en-us/servicesagreement/), SALT §3 | Store §12 points to the app's supplied license, or SALT when no different license is supplied. SALT §3 restricts reverse engineering, decompilation and disassembly, with express applicable-law exceptions, as well as copying and making the application available to others. No separate original-game installation/checkout EULA was obtained for this review. US SALT is not proof of identical terms in every region. |

## Other original-game storefronts

| Platform/store | Primary source | Finding and limits |
|---|---|---|
| PlayStation Store | [Original game's listing](https://store.playstation.com/en-us/product/UP5245-PPSA02452_00-6063362694848820); [Software EULA (Australia)](https://www.playstation.com/en-au/legal/software-eula/), §§1.3–1.4 | The platform terms extend to other publishers' PlayStation software alongside publisher terms. §1.4 restricts derivative works, modification, reverse engineering, decompilation and bypassing security. No separate Subnautica publisher EULA was verified; regional terms must be checked. |
| Nintendo eShop | [Nintendo Switch User Agreement](https://en-americas-support.nintendo.com/app/answers/detail/a_id/48058/~/nintendo-switch:-user-agreement), §1 | The platform agreement includes compatible/authorized software and restricts reverse engineering, decompilation, modification and derivative works unless permitted by law. A separate game-specific EULA was not verified, and the product page could not be fetched during this review. This is a platform-terms finding, not a complete game-specific license review. |
| Apple App Store (mobile port) | [Original mobile game's listing](https://apps.apple.com/us/app/subnautica/id6478639011); [Apple Standard EULA](https://www.apple.com/legal/internet-services/itunes/dev/stdeula/), scope of license | Apple's default applies unless the provider supplies a custom EULA. It restricts copying, reverse engineering, source derivation, modification and derivative works, with applicable-law/open-source exceptions. No separate publisher custom EULA was verified. The mobile port is not an Atlas import target. |
| Google Play (mobile port) | [Google Play Terms](https://play.google.com/about/play-terms/), §4; [Playdigious game support](https://playdigious.helpshift.com/hc/en/32-subnautica/) | §4 limits use, modification and redistribution and prohibits bypassing protections. It also permits additional provider EULAs. A Subnautica-specific Playdigious EULA was not obtained: the direct listing fetch failed. No conclusion about a game-specific reverse-engineering clause is made from the platform terms alone. The mobile port is unsupported. |

## Implications for Atlas

- Atlas's MIT license covers its authored code only. It does not license the game,
  extracted assets, decompiled code, or exports containing game material.
- These terms present a substantive contractual/IP concern for extraction and
  code inspection. Not bundling assets, renaming the program, and adding a
  disclaimer do not resolve that concern or establish a legal exception.
- Whether a particular interoperability/research use is protected depends on the
  applicable law and facts. This review does not assert that an exception applies.
- Before relying on a permission claim, obtain the terms actually presented with
  each intended installation/checkout and any written rights-holder permission
  covering extraction, reverse engineering and distribution of derived outputs.
  No rights holder was contacted during this task.
- Public screenshots and exported maps may contain game content even when the
  binary download does not. Their publication needs its own permission analysis.

No claim of having read an unavailable, game-specific EULA is made. The table
separates verified platform clauses from the remaining installation-specific gaps.
