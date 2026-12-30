# File Manager project rules

- **Never reload icons or thumbnails when changing folders.** Keep file type icons (`FILE_ICON_CACHE` in `src/ui.rs`) cached across folders without clearing the whole cache when it grows, and keep decoded thumbnails across folders (`THUMB_CACHE_LIMIT` must stay at 32 or higher). `request_thumbs` must prefill visible thumbnails from the disk cache synchronously so returning to a folder does not flash generic icons before the real thumbnail appears. Folder icons use `FOLDER_ICON_CACHE` separately. This regression was reported twice by the user; do not shrink these caches or clear them on navigation to chase a memory number.
- **Memory and CPU budget:** idle RssAnon must stay at or below 20 MB and average idle CPU at or below 2 %. Measure with `python3 scripts/measure.py <pid> 10` only on the deployed app when idle.
- **UI:** Windows 11 Explorer look, Spanish labels, Selawik font, Fluent icons. Do not re-add the removed `+` tab button; tabs are Chrome-style.
- **Testing:** run builds, clippy, tests and GUI tests only in GitHub Actions CI, never on the user's PC. CI must cover archive and thumbnail tools instead of skipping them.
