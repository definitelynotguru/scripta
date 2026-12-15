use rune::Icon;

const fn stroke(name: &'static str, body: &'static str) -> Icon {
    Icon {
        name,
        view: 24.0,
        body,
    }
}



pub static LOCK: Icon = stroke(
    "lock",
    r#"<rect x="3" y="11" width="18" height="11" rx="2" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/><path d="M7 11V7a5 5 0 0 1 10 0v4" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"#,
);
pub static LOCK_OPEN: Icon = stroke(
    "lock-open",
    r#"<rect x="3" y="11" width="18" height="11" rx="2" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/><path d="M7 11V7a5 5 0 0 1 9.9-1" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"#,
);

pub static MOUSE_POINTER: Icon = stroke(
    "pointer",
    r#"<path d="m4 4 7.07 17 2.51-7.39L21 11.07z" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"#,
);
pub static DIAMOND: Icon = stroke(
    "diamond",
    r#"<path d="M2.7 10.3a2.41 2.41 0 0 0 0 3.41l7.59 7.59a2.41 2.41 0 0 0 3.41 0l7.59-7.59a2.41 2.41 0 0 0 0-3.41L13.7 2.71a2.41 2.41 0 0 0-3.41 0z" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"#,
);
pub static ERASER: Icon = stroke(
    "eraser",
    r#"<path d="m7 21-4.3-4.3c-1-1-1-2.5 0-3.4l9.6-9.6c1-1 2.5-1 3.4 0l5.6 5.6c1 1 1 2.5 0 3.4L13 21" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/><path d="M22 21H7" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/><path d="m5 11 9 9" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"#,
);

pub static CLOUD: Icon = stroke(
    "cloud",
    r#"<path d="M17.5 19a4.5 4.5 0 1 0 0-9h-1.8A7 7 0 1 0 4 15.3" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/><path d="M12 12v9M8 17l4 4 4-4" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"#,
);

pub static EYE: Icon = stroke(
    "eye",
    r#"<path d="M2 12S5.5 5 12 5S22 12 22 12S18.5 19 12 19S2 12 2 12Z" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/><circle cx="12" cy="12" r="3" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"#,
);
pub static REFRESH_CCW: Icon = stroke(
    "refresh-ccw",
    r#"<path d="M21 12A9 9 0 1 1 19.53 5.53L21 7M21 3V7H17" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"#,
);
pub static MOON: Icon = stroke(
    "moon",
    r#"<path d="M21 12.79A9 9 0 1 1 11.21 3A7 7 0 0 0 21 12.79Z" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"#,
);
pub static SUN: Icon = stroke(
    "sun",
    r#"<circle cx="12" cy="12" r="4" fill="none" stroke="currentColor" stroke-width="2"/><path d="M12 2V4M12 20V22M4.93 4.93L6.34 6.34M17.66 17.66L19.07 19.07M2 12H4M20 12H22M4.93 19.07L6.34 17.66M17.66 6.34L19.07 4.93" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"#,
);

pub static GLOBE: Icon = stroke(
    "globe",
    r#"<circle cx="12" cy="12" r="10" fill="none" stroke="currentColor" stroke-width="2"/><path d="M2 12H22M12 2A15.3 15.3 0 0 1 16 12A15.3 15.3 0 0 1 12 22A15.3 15.3 0 0 1 8 12A15.3 15.3 0 0 1 12 2Z" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"#,
);
pub static LOCATE_FIXED: Icon = stroke(
    "locate-fixed",
    r#"<path d="M2 12L5 12M19 12L22 12M12 2L12 5M12 19L12 22" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/><circle cx="12" cy="12" r="7" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"#,
);

pub static INFO: Icon = stroke(
    "info",
    r#"<circle cx="12" cy="12" r="10" fill="none" stroke="currentColor" stroke-width="2"/><path d="M12 16V12M12 8H12.01" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"#,
);
pub static FLAME: Icon = stroke(
    "flame",
    r#"<path d="M8.5 14.5A2.5 2.5 0 0 0 11 12C11 10.62 10.5 10 10 9C8.928 6.857 9.776 4.946 12 3C12.5 5.5 14 7.9 16 9.5C18 11.1 19 13 19 15A7 7 0 1 1 5 15C5 13.847 5.433 12.706 6 12A2.5 2.5 0 0 0 8.5 14.5Z" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"#,
);
pub static TRIANGLE_ALERT: Icon = stroke(
    "triangle-alert",
    r#"<path d="M21.73 18L13.73 4A2 2 0 0 0 10.25 4L2.27 18A2 2 0 0 0 4 21H20A2 2 0 0 0 21.73 18Z" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/><path d="M12 9V13M12 17H12.01" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"#,
);
pub static SQUARE_CHECK: Icon = stroke(
    "square-check",
    r#"<rect x="3" y="3" width="18" height="18" rx="2" fill="none" stroke="currentColor" stroke-width="2"/><path d="M9 12L11 14L15 10" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"#,
);
pub static HELP_CIRCLE: Icon = stroke(
    "help-circle",
    r#"<circle cx="12" cy="12" r="10" fill="none" stroke="currentColor" stroke-width="2"/><path d="M9.09 9A3 3 0 0 1 14.92 10C14.92 12 12 13 12 13M12 17H12.01" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"#,
);

pub static EXTERNAL_LINK: Icon = stroke(
    "external-link",
    r#"<path d="M18 13V19A2 2 0 0 1 16 21H5A2 2 0 0 1 3 19V8A2 2 0 0 1 5 6H11M15 3H21V9M10 14L21 3" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"#,
);

pub static CODE: Icon = stroke(
    "code",
    r#"<path d="M16 18L22 12L16 6M8 6L2 12L8 18" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"#,
);
pub static NOTEBOOK: Icon = stroke(
    "notebook",
    r#"<path d="M4 19.5A2.5 2.5 0 0 1 6.5 17H20V2H6.5A2.5 2.5 0 0 0 4 4.5V19.5ZM4 19.5A2.5 2.5 0 0 0 6.5 22H20V17" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"#,
);
pub static SEND: Icon = stroke(
    "send",
    r#"<path d="M22 2L11 13M22 2L15 22L11 13L2 9L22 2Z" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"#,
);
pub static FILE_TEXT: Icon = stroke(
    "file-text",
    r#"<path d="M15 2H6A2 2 0 0 0 4 4V20A2 2 0 0 0 6 22H18A2 2 0 0 0 20 20V7L15 2Z" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/><path d="M14 2V8H20M16 13H8M16 17H8M10 9H8" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"#,
);
pub static CALCULATOR: Icon = stroke(
    "calculator",
    r#"<rect x="4" y="2" width="16" height="20" rx="2" fill="none" stroke="currentColor" stroke-width="2"/><path d="M8 6H16M8 12H8.01M12 12H12.01M16 12H16.01M8 16H8.01M12 16H12.01M16 16H16.01M8 20H8.01M12 20H12.01M16 20H16.01" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"/>"#,
);
pub static RECTANGLE: Icon = stroke(
    "rectangle",
    r#"<rect x="4" y="6" width="16" height="12" rx="1" fill="none" stroke="currentColor" stroke-width="2"/>"#,
);
pub static CIRCLE: Icon = stroke(
    "circle",
    r#"<circle cx="12" cy="12" r="8" fill="none" stroke="currentColor" stroke-width="2"/>"#,
);
pub static PENCIL: Icon = stroke(
    "pencil",
    r#"<path d="M17 3a2.85 2.83 0 1 1 4 4L7.5 20.5 2 22l1.5-5.5Z" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"#,
);
pub static COPY: Icon = stroke(
    "copy",
    r#"<rect width="14" height="14" x="8" y="8" rx="2" ry="2" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/><path d="M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"#,
);
pub static PEN_TOOL: Icon = stroke(
    "pen-tool",
    r#"<path d="M12 19L19 12L22 15L15 22L12 19Z" fill="none" stroke="currentColor" stroke-width="2" stroke-linejoin="round"/><path d="M18 13L13 18M14 5L19 10M14 5L11 2L2 11L5 14M14 5L5 14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"#,
);
pub static BLOCKS: Icon = stroke(
    "blocks",
    r#"<rect x="3" y="3" width="7" height="7" rx="1" fill="none" stroke="currentColor" stroke-width="2"/><rect x="14" y="3" width="7" height="7" rx="1" fill="none" stroke="currentColor" stroke-width="2"/><rect x="3" y="14" width="7" height="7" rx="1" fill="none" stroke="currentColor" stroke-width="2"/><rect x="14" y="14" width="7" height="7" rx="1" fill="none" stroke="currentColor" stroke-width="2"/>"#,
);
pub static SETTINGS: Icon = stroke(
    "settings",
    r#"<circle cx="12" cy="12" r="3" fill="none" stroke="currentColor" stroke-width="2"/><path d="M19.4 15A1.65 1.65 0 0 0 21 13.6V10.4A1.65 1.65 0 0 0 19.4 9L18.36 8.74A1.65 1.65 0 0 1 17.11 7.49L17.37 6.45A1.65 1.65 0 0 0 16.35 4.63L13.62 3.86A1.65 1.65 0 0 0 11.69 4.5L10.91 5.28A1.65 1.65 0 0 1 9.28 5.28L8.5 4.5A1.65 1.65 0 0 0 6.57 3.86L3.84 4.63A1.65 1.65 0 0 0 2.81 6.45L3.07 7.49A1.65 1.65 0 0 1 1.82 8.74L0.78 9A1.65 1.65 0 0 0 0 10.4V13.6A1.65 1.65 0 0 0 0.78 15L1.82 15.26A1.65 1.65 0 0 1 3.07 16.51L2.81 17.55A1.65 1.65 0 0 0 3.84 19.37L6.57 20.14A1.65 1.65 0 0 0 8.5 19.5L9.28 18.72A1.65 1.65 0 0 1 10.91 18.72L11.69 19.5A1.65 1.65 0 0 0 13.62 20.14L16.35 19.37A1.65 1.65 0 0 0 17.37 17.55L17.11 16.51A1.65 1.65 0 0 1 18.36 15.26L19.4 15Z" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linejoin="round"/>"#,
);
pub static INBOX: Icon = stroke(
    "inbox",
    r#"<path d="M22 12H16L14 15H10L8 12H2" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/><path d="M5.45 5.11L2 12V18A2 2 0 0 0 4 20H20A2 2 0 0 0 22 18V12L18.55 5.11A2 2 0 0 0 16.76 4H7.24A2 2 0 0 0 5.45 5.11Z" fill="none" stroke="currentColor" stroke-width="2" stroke-linejoin="round"/>"#,
);
pub static STAR: Icon = stroke(
    "star",
    r#"<path d="M12 2L15.09 8.26L22 9.27L17 14.14L18.18 21.02L12 17.77L5.82 21.02L7 14.14L2 9.27L8.91 8.26L12 2Z" fill="none" stroke="currentColor" stroke-width="2" stroke-linejoin="round"/>"#,
);
pub static LIBRARY: Icon = stroke(
    "library",
    r#"<path d="M4 19.5A2.5 2.5 0 0 1 6.5 17H20M4 19.5A2.5 2.5 0 0 0 6.5 22H20V2H6.5A2.5 2.5 0 0 0 4 4.5V19.5Z" fill="none" stroke="currentColor" stroke-width="2" stroke-linejoin="round"/>"#,
);
pub static TRASH: Icon = stroke(
    "trash",
    r#"<path d="M3 6H5H21M8 6V4A2 2 0 0 1 10 2H14A2 2 0 0 1 16 4V6M19 6V20A2 2 0 0 1 17 22H7A2 2 0 0 1 5 20V6M10 11V17M14 11V17" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"#,
);
pub static FOLDER: Icon = stroke(
    "folder",
    r#"<path d="M20 20A2 2 0 0 0 22 18V8A2 2 0 0 0 20 6H12L10 4H4A2 2 0 0 0 2 6V18A2 2 0 0 0 4 20H20Z" fill="none" stroke="currentColor" stroke-width="2" stroke-linejoin="round"/>"#,
);
pub static TAG: Icon = stroke(
    "tag",
    r#"<path d="M12 2H2V12L12 22L22 12L12 2Z" fill="none" stroke="currentColor" stroke-width="2" stroke-linejoin="round"/><circle cx="7" cy="7" r="1.5" fill="currentColor"/>"#,
);
pub static PLUS: Icon = stroke(
    "plus",
    r#"<path d="M12 5V19M5 12H19" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"/>"#,
);
pub static SEARCH: Icon = stroke(
    "search",
    r#"<circle cx="11" cy="11" r="8" fill="none" stroke="currentColor" stroke-width="2"/><path d="M21 21L16.65 16.65" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"/>"#,
);
pub static UPLOAD: Icon = stroke(
    "upload",
    r#"<path d="M21 15V19A2 2 0 0 1 19 21H5A2 2 0 0 1 3 19V15M17 8L12 3L7 8M12 3V15" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"#,
);
pub static X: Icon = stroke(
    "x",
    r#"<path d="M18 6L6 18M6 6L18 18" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"/>"#,
);

pub static IMAGE: Icon = stroke(
    "image",
    r#"<rect x="3" y="3" width="18" height="18" rx="2" fill="none" stroke="currentColor" stroke-width="2"/><circle cx="9" cy="9" r="2" fill="none" stroke="currentColor" stroke-width="2"/><path d="M21 15L16 10L5 21" fill="none" stroke="currentColor" stroke-width="2" stroke-linejoin="round"/>"#,
);
pub static TEXT: Icon = stroke(
    "text",
    r#"<path d="M4 7V5H20V7M12 5V19M9 19H15" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"/>"#,
);

pub static PANEL_LEFT: Icon = stroke(
    "panel-left",
    r#"<rect x="3" y="4" width="18" height="16" rx="2" fill="none" stroke="currentColor" stroke-width="2"/><path d="M9 4V20" fill="none" stroke="currentColor" stroke-width="2"/>"#,
);
pub static PANEL_RIGHT: Icon = stroke(
    "panel-right",
    r#"<rect x="3" y="4" width="18" height="16" rx="2" fill="none" stroke="currentColor" stroke-width="2"/><path d="M15 4V20" fill="none" stroke="currentColor" stroke-width="2"/>"#,
);
pub static CHEVRON_UP: Icon = stroke(
    "chevron-up",
    r#"<path d="M18 15L12 9L6 15" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"#,
);
pub static CHEVRON_DOWN: Icon = stroke(
    "chevron-down",
    r#"<path d="M6 9L12 15L18 9" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"#,
);
pub static CHEVRON_LEFT: Icon = stroke(
    "chevron-left",
    r#"<path d="m15 18-6-6 6-6" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"#,
);
pub static CHEVRON_RIGHT: Icon = stroke(
    "chevron-right",
    r#"<path d="M9 18L15 12L9 6" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"#,
);

pub static NETWORK: Icon = stroke(
    "network",
    r#"<circle cx="6" cy="6" r="3" fill="none" stroke="currentColor" stroke-width="2"/><circle cx="18" cy="6" r="3" fill="none" stroke="currentColor" stroke-width="2"/><circle cx="12" cy="18" r="3" fill="none" stroke="currentColor" stroke-width="2"/><path d="M8.5 8L10.3 15.2M15.5 8L13.7 15.2M9 6H15" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"/>"#,
);
pub static PRESENTATION: Icon = stroke(
    "presentation",
    r#"<path d="M2 3H22M4 3V15A2 2 0 0 0 6 17H18A2 2 0 0 0 20 15V3M12 17V21M8 21L12 17L16 21" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"#,
);
pub static MINUS: Icon = stroke(
    "minus",
    r#"<path d="M5 12H19" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"/>"#,
);
pub static MAXIMIZE: Icon = stroke(
    "maximize",
    r#"<path d="M8 3H5A2 2 0 0 0 3 5V8M16 3H19A2 2 0 0 1 21 5V8M16 21H19A2 2 0 0 0 21 19V16M8 21H5A2 2 0 0 1 3 19V16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"/>"#,
);
pub static DOWNLOAD: Icon = stroke(
    "download",
    r#"<path d="M21 15V19A2 2 0 0 1 19 21H5A2 2 0 0 1 3 19V15M7 10L12 15L17 10M12 15V3" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"#,
);
pub static ARROW_LEFT: Icon = stroke(
    "arrow-left",
    r#"<path d="M19 12H5M12 19L5 12L12 5" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"#,
);
pub static ARROW_RIGHT: Icon = stroke(
    "arrow-right",
    r#"<path d="M5 12H19M12 5L19 12L12 19" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"#,
);
pub static ZAP: Icon = stroke(
    "zap",
    r#"<path d="M13 2L3 14H12L11 22L21 10H12L13 2Z" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"#,
);

pub static CHECK: Icon = stroke(
    "check",
    r#"<path d="M20 6L9 17L4 12" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"#,
);
pub static CLOCK: Icon = stroke(
    "clock",
    r#"<circle cx="12" cy="12" r="9" fill="none" stroke="currentColor" stroke-width="2"/><path d="M12 7V12L15.5 14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"#,
);
pub static CALENDAR: Icon = stroke(
    "calendar",
    r#"<rect x="3" y="4" width="18" height="17" rx="2" fill="none" stroke="currentColor" stroke-width="2"/><path d="M8 2V6M16 2V6M3 10H21" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"/>"#,
);
pub static MORE_HORIZONTAL: Icon = stroke(
    "more-horizontal",
    r#"<circle cx="5" cy="12" r="1.5" fill="currentColor"/><circle cx="12" cy="12" r="1.5" fill="currentColor"/><circle cx="19" cy="12" r="1.5" fill="currentColor"/>"#,
);
pub static FLAG: Icon = stroke(
    "flag",
    r#"<path d="M5 21V4" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"/><path d="M5 4H19L16 8.5L19 13H5" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"#,
);

pub static BRACES: Icon = stroke(
    "braces",
    r#"<path d="M8 3H7a2 2 0 0 0-2 2v5a2 2 0 0 1-2 2 2 2 0 0 1 2 2v5c0 1.1.9 2 2 2h1" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/><path d="M16 21h1a2 2 0 0 0 2-2v-5c0-1.1.9-2 2-2a2 2 0 0 1-2-2V5a2 2 0 0 0-2-2h-1" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"#,
);
