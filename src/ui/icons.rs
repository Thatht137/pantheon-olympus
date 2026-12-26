pub(super) const HOME: &str = "🏠";
pub(super) const FOLDER: &str = "📂";
pub(super) const MICROSCOPE: &str = "🔬";
pub(super) const BOOKS: &str = "📚";
pub(super) const TEMPLE: &str = "🏛️";
pub(super) const BRAIN: &str = "🧠";
pub(super) const CLOCK: &str = "🕰️";
pub(super) const CABINET: &str = "🗄️";
pub(super) const GEAR: &str = "⚙️";
pub(super) const PAGE: &str = "📄";
pub(super) const TROPHY: &str = "🏆";
pub(super) const SCROLL: &str = "📜";
pub(super) const CASE: &str = "💼";
pub(super) const NOTE: &str = "📝";
pub(super) const MEDAL: &str = "🏅";
pub(super) const FLASK: &str = "⚗️";
pub(super) const BULB: &str = "💡";
pub(super) const TELESCOPE: &str = "🔭";
pub(super) const DIVIDERS: &str = "🗂️";
pub(super) const PICTURE: &str = "🖼️";
pub(super) const LINK: &str = "🔗";

pub(super) const MONITOR: &str = "🖥️";
pub(super) const BRANCH: &str = "🔀";
pub(super) const LAPTOP: &str = "💻";
pub(super) const CALENDAR: &str = "📅";
pub(super) const FIRE: &str = "🔥";
pub(super) const OCR: &str = "📑";
pub(super) const COMPASS: &str = "🧭";

// 与 fluent.bmp 中的图标顺序一致。
#[cfg(any(windows, test))]
pub(super) const ALL: [&str; 28] = [
    HOME, FOLDER, MICROSCOPE, BOOKS, TEMPLE, BRAIN, CLOCK, CABINET, GEAR, PAGE, TROPHY, SCROLL,
    CASE, NOTE, MEDAL, FLASK, BULB, TELESCOPE, DIVIDERS, PICTURE, LINK, MONITOR, BRANCH, LAPTOP,
    CALENDAR, FIRE, OCR, COMPASS,
];
