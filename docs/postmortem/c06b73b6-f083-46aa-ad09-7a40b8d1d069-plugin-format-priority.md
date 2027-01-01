# Choose a single format for a verified product

English | [中文](c06b73b6-f083-46aa-ad09-7a40b8d1d069-plugin-format-priority.zh.md)

## Requirement change

The picker asked for a format on each product row. A separate pair of rows for Ample Guitar SC had matching display names in the screenshot. Names did not establish whether their class IDs identified the same product.

## Product identity and focus

[Product grouping](../../ui/src/plugins/placement/products.rs) keeps the complete VST2 replacement UID, vendor, name and role checks. Ambiguous identities need an explicit mapping. Settings keeps diagnostics per format and stores the preferred order. Each picker uses the highest eligible candidate for a new choice. A query can match another member. A drag retains its original fingerprint and fails if the candidate becomes invalid.

During integration, clicking a result could move focus out of the search field before the second press. [Mouse dispatch](../../ui/src/mouse.rs) now identifies the catalog search field specifically so double-click can finish without treating every text input as a picker.

## Verification

The `plugin_format_order_input_` tests exercise all six orders and reset. `verified_pairs_have_one_row_and_unverified_names_require_explicit_links` checks automatic and explicit grouping. The Browser and placement tests cover search, fallback and the emitted choice. These simulations passed. The real catalog and class IDs from the screenshot were unavailable for verification. No scan or plug-in load was performed.
