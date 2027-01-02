# Choose a single format for a verified product

English | [中文](c06b73b6-f083-46aa-ad09-7a40b8d1d069-plugin-format-priority.zh.md)

## Requirement change

The picker asked for a format on each product row. A separate pair of rows for Ample Guitar SC had matching display names in the screenshot. Names did not establish whether their class IDs identified the same product.

The revised requirement also hides the selected format when adding or replacing a plug-in. The [Browser](../../ui/src/panels/plugin_browser.rs), [slot and Inspector picker](../../ui/src/plugins/placement/picker.rs) and [module network](../../ui/src/panels/mixer/network/catalog.rs) now use the same product label. Ambiguous names show vendor and class ID. [Offline placeholders](../../ui/src/plugins/devices.rs) expose format selection only on expansion. Settings and placed devices retain exact format details.

## Product identity and focus

[Product grouping](../../ui/src/plugins/placement/products.rs) keeps the complete VST2 replacement UID, vendor, name and role checks. Ambiguous identities need an explicit mapping. Settings keeps diagnostics per format and stores the preferred order. Each picker uses the highest eligible candidate for a new choice. A query can match another member. A drag retains its original fingerprint and fails if the candidate becomes invalid.

During integration, clicking a result could move focus out of the search field before the second press. [Mouse dispatch](../../ui/src/mouse.rs) now identifies the catalog search field specifically so double-click can finish without treating every text input as a picker.

## Duplicate rows with independent class IDs

The Windows catalog reported Arturia's Analog Lab V as an instrument in both formats. The VST2 class was `416C6176`. The VST3 class was `4172747541564953416C617650726F63`. The old automatic rule required a complete replacement UID starting with `565354`, so these modules appeared separately without a manual link. It also had no automatic match for CLAP.

For new choices only, compare the complete vendor, product name, known role and module filename without its extension across the full catalog before filtering. Require one candidate per format and unique valid class IDs. Respect manual links and reject contradictory replacement IDs. Keep this grouping separate from verified replacement advice. Show **Choose in Browser** only if the Browser would select the verified candidate. Never use these display matches to resolve an existing instance.

## Different module filenames

Of five Windows pairs with different filenames, Ample Ethno U, Ample Guitar M, ValhallaFreqEcho and ValhallaSpaceModulator already matched the complete replacement UID. Ample Guitar SC used `AGSC.vst3` and `Ample Guitar SC.dll`. Its VST3 ID `ABCDEF019182FAEB4170736441677363` contains the VST2 code `41677363` after a fixed marker and a nonzero four-byte manufacturer code. The picker accepts this layout for a unique pair with matching metadata. A shared suffix, an abbreviation or an architecture tag alone cannot link processors. A conflicting embedded code blocks inference even for matching filenames.

## Inspector request timing

The macOS build at `7174a281` compiled, but the [Inspector placement test](../../ui/src/plugins/placement/tests.rs) expected a request on opening **Plug-in devices**. With a CLAP effect in slot zero, the collapsed [Inspector](../../ui/src/plugins/devices.rs) had already queued `list_plugin_devices` for the parts summary. The test now consumes that request through `take_status_request`, checks that the next idle frame sends no duplicate, delivers the reply and opens the panel without another request. The [network picker frame failure](d5ed8b76-f915-46fb-bac9-c7a95e116eb4-headless-texture-delta.md) was independent.

## Verification

The original simulations passed for all six orders, reset, replacement UIDs, manual links, search and placement. The Ample screenshot's actual class IDs were unavailable.

The updated [product tests](../../ui/src/plugins/placement/products/tests.rs) use the reported IDs with synthetic fingerprints and cover conflicting identities. A read-only comparison against the five catalog pairs confirmed four replacement UIDs and one embedded code. [Browser](../../ui/src/panels/plugin_browser/tests.rs), [placement](../../ui/src/plugins/placement/tests.rs) and [network](../../ui/src/panels/mixer/network/tests.rs) tests check visible labels and the selected format, class and fingerprint. The format and GUI path checks passed.

At `d74074f9`, all 45 targeted tests passed on Windows and all 44 passed on macOS. Both runs included the corrected `network_picker_shows_one_product_and_pins_the_first_scanned_format` and `inspector_catalog_uses_slot_rules_and_reviews_unknown_roles_and_replacements` tests.

On the Windows desktop at `4aa20df3`, **Browser → Plug-ins** showed no format labels in any of these search results.

| Search | Rows | Products |
| --- | --- | --- |
| `Analog` | 1 | Analog Lab V |
| `AGSC` | 1 | Ample Guitar SC |
| `Ample` | 3 | Ample Ethno U, Ample Guitar M and Ample Guitar SC, once each |

The Windows check left the user's preferences unchanged. Switching through all six priority orders on a live desktop and checking the picker on the macOS desktop remain unverified.
