// Default settings for tests, matching `Settings::default()` in src-tauri/src/settings.rs.
import type { Settings } from "../lib/ipc";
import { DEFAULT_PRESETS } from "../editor/presets";

export const testSettings: Settings = {
  schema_version: 1,
  device_id: "d",
  library_path: null,
  theme: { palette: 1, variant: "system" },
  editor: {
    default_font: "literata",
    default_size: 18,
    zoom: 1,
    words_per_page: 250,
    autolink: true,
    smart_quotes: true,
    focus_dim: true,
    typewriter: false,
    header_presets: DEFAULT_PRESETS,
  },
  recent_documents: [],
  layout: {
    left_width: 260,
    right_width: 300,
    left_collapsed: false,
    right_collapsed: false,
  },
  tree_state: {},
  view: { show_word_counts: false, folder_count: "sum" },
  backup: {
    enabled: true,
    location: null,
    hourly: true,
    daily_at: "03:00",
    encrypt: false,
    recipient: null,
    systemd_timer: false,
    nagged: false,
  },
  goals: {
    week_start: "monday",
    default_count_mode: "net",
    count_external_edits: true,
    count_drafts: false,
    reminder: { enabled: false, time: "20:00" },
    daily_streak_threshold: 1,
    show_streaks: true,
    celebrate: true,
  },
};
