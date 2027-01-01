# Many IDs for one missing link exhausted the search limit

English | [中文](d460c4fc-efc7-48ea-984f-aeba928ecfef-relink-shared-members.zh.md)

## Trigger and cause

More than 128 media IDs could refer to one missing package member. Counting rows before grouping rejected the entire preview. Splitting the rows would also let the user select only part of a shared link or miss a protected ARA binding.

## Correction

[Preview construction](../../engine/src/session/media/relink.rs) counts a package path once and retains each ID and clip count. ARA protection spans the whole member. [Confirmation](../../engine/src/session/media/relink/publication.rs) requires the same candidate for every ID and publishes one link. Loose references still count individually.

## Verification and limits

[The shared-member tests](../../engine/src/session/media/relink/tests.rs) exercise 130 IDs, partial selection, ARA protection, one candidate and undo. The [headless panel test](../../ui/src/media/relink/tests.rs) selects one candidate and checks the request for both IDs without any candidate paths. These checks passed on macOS arm64. Full-scale projects and real ARA hosts remain untested.
