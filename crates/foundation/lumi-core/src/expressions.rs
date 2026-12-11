//! Shared face artwork (72 expressions, with optional 2-frame micro-animation).

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Expression {
    Idle,
    Happy,
    Shy,
    Sleepy,
    Peek,
    Sad,
    Dizzy,
    Angry,
    Vibing,
    Singing,
    Thinking,
    Working,
    Done,
    Error,
    Money,
    Slacking,
    Offwork,
    Sunny,
    Rainy,
    Cold,
    Charging,
    LowAlert,
    DropReady,
    Notify,
    Yawn,
    Watching,
    Stretch,
    Daydream,
    Wink,
    Love,
    Shocked,
    Smug,
    Surprised,
    Annoyed,
    Rock,
    Chill,
    DJ,
    MusicSad,
    Muted,
    Bass,
    Idea,
    Praise,
    Confused,
    Listening,
    Scanning,
    Proud,
    Boss,
    Overtime,
    Coffee,
    Overloaded,
    Thunder,
    Snow,
    Hot,
    Wind,
    Night,
    Chewing,
    Offline,
    Shield,
    Wary,
    Yielding,
    Squeezed,
    Relieved,
    Pushing,
    GameFocus,
    GameWin,
    GameLost,
    GameMvp,
    GameLag,
    Cat,
    Ghost,
    Alien,
    Angel,
}

pub struct Face {
    pub name: &'static str,
    pub group: &'static str,
    body: &'static str,
    alt_body: Option<&'static str>,
}

impl Face {
    pub fn svg(&self, ink: &str) -> String {
        self.svg_frame(ink, 0)
    }

    pub fn svg_frame(&self, ink: &str, frame: usize) -> String {
        let body = if frame & 1 == 1 {
            self.alt_body.unwrap_or(self.body)
        } else {
            self.body
        };
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="48" height="24" viewBox="0 0 48 24" color="{ink}">{body}</svg>"#
        )
    }

    pub fn has_alt_frame(&self) -> bool {
        self.alt_body.is_some()
    }
}

impl Expression {
    pub fn face(self) -> &'static Face {
        &FACES[self as usize]
    }
}

macro_rules! eyes {
    (big) => { r##"<circle cx="15" cy="9" r="3.5"/><circle cx="33" cy="9" r="3.5"/>"## };
    (dot) => { r##"<circle cx="15" cy="9" r="2.5"/><circle cx="33" cy="9" r="2.5"/>"## };
    (up) => { r##"<circle cx="15" cy="6" r="2.7"/><circle cx="33" cy="6" r="2.7"/>"## };
    (side) => { r##"<ellipse cx="18" cy="9" rx="2.5" ry="3.2"/><ellipse cx="36" cy="9" rx="2.5" ry="3.2"/>"## };
    (asym) => { r##"<circle cx="15" cy="8" r="3.3"/><circle cx="33" cy="10" r="1.8"/>"## };
    (shades) => { r##"<rect x="10" y="6" width="10" height="6" rx="2"/><rect x="28" y="6" width="10" height="6" rx="2"/><path d="M20 8h8" stroke="currentColor" stroke-width="2"/>"## };
    (visor) => { r##"<rect x="10" y="6" width="28" height="6" rx="3" fill="#38bdf8"/><path d="M16 8h11" stroke="#e0f2fe" stroke-width="1" stroke-linecap="round"/>"## };
    (star) => { r##"<path d="M15 4l1.2 3.5L20 9l-3.8 1.4L15 14l-1.2-3.6L10 9l3.8-1.5z M33 4l1.2 3.5L38 9l-3.8 1.4L33 14l-1.2-3.6L28 9l3.8-1.5z" fill="#fbbf24"/>"## };
    (spiral) => { r##"<path d="M17 9c0-3-5-3-5 1 0 4 8 4 8-2 0-3-3-5-6-5 M35 9c0-3-5-3-5 1 0 4 8 4 8-2 0-3-3-5-6-5" fill="none" stroke="currentColor" stroke-width="1.6"/>"## };
    (tired) => { r##"<circle cx="15" cy="10" r="2.3"/><circle cx="33" cy="10" r="2.3"/><path d="M11 15q4 2 8 0m10 0q4 2 8 0" stroke="#94a3b8" fill="none"/>"## };
    (smug) => { r##"<circle cx="16" cy="10" r="1.8"/><circle cx="34" cy="10" r="1.8"/><path d="M11 7h8m10 0h8" stroke="currentColor" stroke-width="2" stroke-linecap="round"/>"## };
    (flat) => { r##"<path d="M11 9h8m10 0h8" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"/>"## };
    (arc) => { r##"<path d="M11 10q4-7 8 0m10 0q4-7 8 0" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"/>"## };
    (closed) => { r##"<path d="M11 8q4 5 8 0m10 0q4 5 8 0" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"/>"## };
    (angry) => { r##"<path d="M11 6l8 5m10 0l8-5" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"/>"## };
    (sad) => { r##"<path d="M11 11l8-5m10 0l8 5" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"/>"## };
    (squint) => { r##"<path d="M12 6l6 3-6 3m24-6l-6 3 6 3" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"/>"## };
    (cross) => { r##"<path d="M12 6l6 6m0-6l-6 6m18-6l6 6m0-6l-6 6" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"/>"## };
}

macro_rules! mouth {
    (smile) => { r##"<path d="M20 16q4 6 8 0" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"/>"## };
    (wave) => { r##"<path d="M19 18q2.5-3 5 0t5 0" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"/>"## };
    (frown) => { r##"<path d="M20 20q4-5 8 0" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"/>"## };
    (line) => { r##"<path d="M21 18h6" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"/>"## };
    (cat) => { r##"<path d="M19 17q2.5 4 5 0 2.5 4 5 0" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"/>"## };
    (o) => { r##"<ellipse cx="24" cy="18" rx="2.8" ry="3.1"/>"## };
    (open) => { r##"<path d="M19 15.8h10q-5 10-10 0z"/>"## };
}

macro_rules! extra {
    (none) => { r##""## };
    (shock) => { r##"<path d="M42 3v5m0 3v.2" stroke="#fbbf24" stroke-width="2" stroke-linecap="round"/>"## };
    (dots) => { r##"<circle cx="38" cy="4" r="1"/><circle cx="41.5" cy="4" r="1"/><circle cx="45" cy="4" r="1"/>"## };
    (note) => { r##"<path d="M42 7V2l4 1.5M42 7c0 2-4 3-4 1s4-3 4-1" fill="none" stroke="#fb923c" stroke-width="1.15"/>"## };
    (bolt) => { r##"<path d="M43 2l-4 6h3l-1 4 5-7h-3z" fill="#fbbf24"/>"## };
    (tear) => { r##"<circle cx="12" cy="15" r="1.6" fill="#38bdf8"/><circle cx="36" cy="15" r="1.6" fill="#38bdf8"/>"## };
    (bulb) => { r##"<circle cx="42" cy="5" r="3" fill="#fbbf24"/><path d="M41 9h2" stroke="#fbbf24" stroke-width="1.6"/>"## };
    (spark) => { r##"<path d="M42 2l1 3 3 1-3 1-1 3-1-3-3-1 3-1z" fill="#fbbf24"/>"## };
    (question) => { r##"<path d="M40 4q0-2 2-2t2 2q0 1-2 2v1m0 3v.2" fill="none" stroke="#38bdf8" stroke-width="1.4" stroke-linecap="round"/>"## };
    (wave_ring) => { r##"<path d="M40 4q3 2 0 4m2-6q5 4 0 8" fill="none" stroke="#38bdf8" stroke-width="1.1" stroke-linecap="round"/>"## };
    (sweat) => { r##"<path d="M42 3q-5 6 0 7 5-1 0-7z" fill="#38bdf8"/>"## };
    (steam) => { r##"<path d="M39 9q3-2 0-4m4 4q3-3 0-6" fill="none" stroke="#fb923c" stroke-width="1.3" stroke-linecap="round"/>"## };
    (snow) => { r##"<path d="M42 2v8m-3.5-6 7 4m-7 0 7-4" stroke="#7dd3fc" stroke-width="1.1" stroke-linecap="round"/>"## };
    (wind) => { r##"<path d="M38 4h6q2 0 2-2M39 7h5" fill="none" stroke="#38bdf8" stroke-width="1.25" stroke-linecap="round"/>"## };
    (moon) => { r##"<path d="M44 2a4 4 0 1 0 2 6 4 4 0 0 1-2-6z" fill="#fbbf24"/>"## };
    (shield) => { r##"<path d="M42 2l4 2v2q0 4-4 5-4-1-4-5V4z" fill="none" stroke="#34d399" stroke-width="1.3"/>"## };
    (blush) => { r##"<ellipse cx="10" cy="14" rx="2.9" ry="1.3" fill="#fb7185"/><ellipse cx="38" cy="14" rx="2.9" ry="1.3" fill="#fb7185"/>"## };
    (halo) => { r##"<ellipse cx="24" cy="3" rx="7" ry="1.5" fill="none" stroke="#fbbf24" stroke-width="1.4"/>"## };
}

macro_rules! face {
    ($name:literal, $group:literal, $eyes:ident, $mouth:ident, $extra:ident) => {
        Face {
            name: $name,
            group: $group,
            body: concat!(
                r#"<g fill="currentColor">"#,
                eyes!($eyes),
                mouth!($mouth),
                extra!($extra),
                "</g>"
            ),
            alt_body: None,
        }
    };
}

pub static FACES: [Face; Expression::Angel as usize + 1] = [
    Face {
        name: "微笑待机",
        group: "日常",
        body: r##"
        <g>
          <rect x="11" y="5.5" width="5" height="8.2" rx="2.5" fill="currentColor"/>
          <rect x="32" y="5.5" width="5" height="8.2" rx="2.5" fill="currentColor"/>
        </g>
        <path d="M19.5 15.2 Q24 19.2 28.5 15.2" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" fill="none"/>
        "##,
        alt_body: None,
    },
    Face {
        name: "开心眯眼",
        group: "日常",
        body: r##"
        <path d="M9.5 11.5 Q13.5 5.5 17.5 11.5" stroke="currentColor" stroke-width="2.6" stroke-linecap="round" fill="none"/>
        <path d="M30.5 11.5 Q34.5 5.5 38.5 11.5" stroke="currentColor" stroke-width="2.6" stroke-linecap="round" fill="none"/>
        <path d="M19.5 15 Q24 19.5 28.5 15" stroke="currentColor" stroke-width="2.3" stroke-linecap="round" fill="none"/>
        "##,
        alt_body: None,
    },
    Face {
        name: "害羞贴贴",
        group: "日常",
        body: r##"
        <ellipse cx="8" cy="14.5" rx="3.4" ry="1.9" fill="#fb7185" opacity="0.7"/>
        <ellipse cx="40" cy="14.5" rx="3.4" ry="1.9" fill="#fb7185" opacity="0.7"/>
        <rect x="11.5" y="6.5" width="4.6" height="7" rx="2.3" fill="currentColor"/>
        <rect x="31.9" y="6.5" width="4.6" height="7" rx="2.3" fill="currentColor"/>
        <path d="M20 15.2 Q22 17.6 24 15.8 Q26 17.6 28 15.2" stroke="currentColor" stroke-width="2" stroke-linecap="round" fill="none"/>
        <path d="M41 6.2 C41 4.8 43 4.8 43 6.2 C43 4.8 45 4.8 45 6.2 C45 7.8 43 9.2 43 9.2 C43 9.2 41 7.8 41 6.2 Z" fill="#fb7185"/>
        "##,
        alt_body: Some(
            r##"
        <ellipse cx="8" cy="14.5" rx="3.7" ry="2.1" fill="#fb7185" opacity="0.88"/>
        <ellipse cx="40" cy="14.5" rx="3.7" ry="2.1" fill="#fb7185" opacity="0.88"/>
        <rect x="11.5" y="6.8" width="4.6" height="6.6" rx="2.3" fill="currentColor"/>
        <rect x="31.9" y="6.8" width="4.6" height="6.6" rx="2.3" fill="currentColor"/>
        <path d="M20 15.2 Q22 17.8 24 15.8 Q26 17.8 28 15.2" stroke="currentColor" stroke-width="2" stroke-linecap="round" fill="none"/>
        <path d="M40.8 4.4 C40.8 2.8 43 2.8 43 4.4 C43 2.8 45.2 2.8 45.2 4.4 C45.2 6.2 43 7.8 43 7.8 C43 7.8 40.8 6.2 40.8 4.4 Z" fill="#fb7185"/>
        "##,
        ),
    },
    Face {
        name: "犯困打盹",
        group: "日常",
        body: r##"
        <path d="M10 10.5 Q13.5 13.8 17 10.5" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" fill="none"/>
        <path d="M31 10.5 Q34.5 13.8 38 10.5" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" fill="none"/>
        <path d="M21 16 Q24 17.8 27 16" stroke="currentColor" stroke-width="2" stroke-linecap="round" fill="none"/>
        <path d="M38.5 5.4h2.6l-2.6 2.8h2.6" fill="none" stroke="#a5b4fc" stroke-width="0.8"/>
        <path d="M42 2h2.8L42 5h2.8" fill="none" stroke="#818cf8" stroke-width="0.8"/>
        "##,
        alt_body: Some(
            r##"
        <path d="M10 11 Q13.5 14.2 17 11" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" fill="none"/>
        <path d="M31 11 Q34.5 14.2 38 11" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" fill="none"/>
        <path d="M21.2 16.4 Q24 18 26.8 16.4" stroke="currentColor" stroke-width="2" stroke-linecap="round" fill="none"/>
        <path d="M39.5 3.6h2.6l-2.6 2.8h2.6" fill="none" stroke="#818cf8" stroke-width="0.85"/>
        "##,
        ),
    },
    Face {
        name: "好奇张望",
        group: "日常",
        body: r##"
        <g>
          <rect x="11" y="5.5" width="5" height="8" rx="2.5" fill="currentColor"/>
          <rect x="32" y="5.5" width="5" height="8" rx="2.5" fill="currentColor"/>
        </g>
        <circle cx="24" cy="16.5" r="1.8" stroke="currentColor" stroke-width="1.9" fill="none"/>
        "##,
        alt_body: None,
    },
    Face {
        name: "委屈瘪嘴",
        group: "日常",
        body: r##"
        <ellipse cx="13.5" cy="10.2" rx="2.6" ry="3.4" transform="rotate(14 13.5 10.2)" fill="currentColor"/>
        <ellipse cx="34.5" cy="10.2" rx="2.6" ry="3.4" transform="rotate(-14 34.5 10.2)" fill="currentColor"/>
        <path d="M19.5 17.5 Q24 13.8 28.5 17.5" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" fill="none"/>
        "##,
        alt_body: None,
    },
    Face {
        name: "晕头转向",
        group: "日常",
        body: r##"
        <g>
          <path d="M13.5 9.5 m-4 0 a4 4 0 1 1 8 0 a2.6 2.6 0 1 1 -5.2 0 a1.2 1.2 0 1 1 2.4 0" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" fill="none"/>
        </g>
        <g>
          <path d="M34.5 9.5 m-4 0 a4 4 0 1 1 8 0 a2.6 2.6 0 1 1 -5.2 0 a1.2 1.2 0 1 1 2.4 0" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" fill="none"/>
        </g>
        <path d="M19 16.8 Q21.5 14.8 24 16.8 T29 16.8" stroke="currentColor" stroke-width="2" stroke-linecap="round" fill="none"/>
        "##,
        alt_body: Some(
            r##"
        <g transform="rotate(180 13.5 9.5)">
          <path d="M13.5 9.5 m-4 0 a4 4 0 1 1 8 0 a2.6 2.6 0 1 1 -5.2 0 a1.2 1.2 0 1 1 2.4 0" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" fill="none"/>
        </g>
        <g transform="rotate(180 34.5 9.5)">
          <path d="M34.5 9.5 m-4 0 a4 4 0 1 1 8 0 a2.6 2.6 0 1 1 -5.2 0 a1.2 1.2 0 1 1 2.4 0" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" fill="none"/>
        </g>
        <path d="M19 16.8 Q21.5 18.4 24 16.8 T29 16.8" stroke="currentColor" stroke-width="2" stroke-linecap="round" fill="none"/>
        "##,
        ),
    },
    Face {
        name: "生气鼓腮",
        group: "日常",
        body: r##"
        <path d="M10 7 L17 10.5 L10 12.5 Z" fill="currentColor"/>
        <path d="M38 7 L31 10.5 L38 12.5 Z" fill="currentColor"/>
        <path d="M20 17 Q24 14.5 28 17" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" fill="none"/>
        <path d="M41 4 L43 6.5 L41 9" stroke="#f87171" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" fill="none"/>
        "##,
        alt_body: None,
    },
    Face {
        name: "听歌晃头",
        group: "音乐",
        body: r##"
        <rect x="11" y="5.5" width="5" height="8.2" rx="2.5" fill="currentColor"/>
        <rect x="32" y="5.5" width="5" height="8.2" rx="2.5" fill="currentColor"/>
        <path d="M19.5 15.2 Q24 19.2 28.5 15.2" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" fill="none"/>
        <path d="M42 7.5V3l2.6 1.2M42 7.5c0 1.4-2.8 2-2.8.7 0-1 1.7-1.5 2.8-1.1" fill="none" stroke="#fb923c" stroke-width="1.05" stroke-linecap="round"/>
        "##,
        alt_body: Some(
            r##"
        <rect x="11" y="6.2" width="5" height="7.4" rx="2.5" fill="currentColor"/>
        <rect x="32" y="6.2" width="5" height="7.4" rx="2.5" fill="currentColor"/>
        <path d="M19.2 15.0 Q24 19.6 28.8 15.0" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" fill="none"/>
        <path d="M42.6 6.2V1.8l2.6 1.2M42.6 6.2c0 1.4-2.8 2-2.8.7 0-1 1.7-1.5 2.8-1.1" fill="none" stroke="#fb923c" stroke-width="1.05" stroke-linecap="round"/>
        "##,
        ),
    },
    Face {
        name: "陶醉哼唱",
        group: "音乐",
        body: r##"
        <path d="M10 10 Q13.5 13.8 17 10" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" fill="none"/>
        <path d="M31 10 Q34.5 13.8 38 10" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" fill="none"/>
        <ellipse cx="24" cy="16.2" rx="2.4" ry="2.8" fill="currentColor"/>
        <path d="M42 7V2l3 1.4M42 7c0 1.8-3.5 2.5-3.5.9 0-1.2 2.1-1.9 3.5-1.4" fill="none" stroke="#fb923c" stroke-width="1.1" stroke-linecap="round"/>
        "##,
        alt_body: Some(
            r##"
        <path d="M10 10.4 Q13.5 14.2 17 10.4" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" fill="none"/>
        <path d="M31 10.4 Q34.5 14.2 38 10.4" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" fill="none"/>
        <ellipse cx="24" cy="16.2" rx="2.9" ry="3.3" fill="currentColor"/>
        <path d="M43 5.5V0.8l3 1.4M43 5.5c0 1.8-3.5 2.5-3.5.9 0-1.2 2.1-1.9 3.5-1.4" fill="none" stroke="#fb923c" stroke-width="1.15" stroke-linecap="round"/>
        "##,
        ),
    },
    Face {
        name: "思考推理",
        group: "工作",
        body: r##"
        <rect x="13" y="4.5" width="4.8" height="7.4" rx="2.4" fill="currentColor"/>
        <rect x="33.5" y="4.5" width="4.8" height="7.4" rx="2.4" fill="currentColor"/>
        <line x1="21" y1="16" x2="27" y2="16" stroke="currentColor" stroke-width="2.1" stroke-linecap="round"/>
        <circle cx="38.5" cy="15.5" r="1.35" fill="#38bdf8"/>
        <circle cx="42" cy="15.5" r="1.0" fill="#818cf8" opacity="0.45"/>
        <circle cx="45.5" cy="15.5" r="1.0" fill="#c084fc" opacity="0.45"/>
        "##,
        alt_body: Some(
            r##"
        <rect x="13" y="4.5" width="4.8" height="7.4" rx="2.4" fill="currentColor"/>
        <rect x="33.5" y="4.5" width="4.8" height="7.4" rx="2.4" fill="currentColor"/>
        <line x1="21" y1="16" x2="27" y2="16" stroke="currentColor" stroke-width="2.1" stroke-linecap="round"/>
        <circle cx="38.5" cy="15.5" r="1.0" fill="#38bdf8" opacity="0.45"/>
        <circle cx="42" cy="14.8" r="1.35" fill="#818cf8"/>
        <circle cx="45.5" cy="15.5" r="1.35" fill="#c084fc"/>
        "##,
        ),
    },
    Face {
        name: "专注干活",
        group: "工作",
        body: r##"
        <rect x="10" y="7.5" width="7" height="4.8" rx="2.2" fill="currentColor"/>
        <rect x="31" y="7.5" width="7" height="4.8" rx="2.2" fill="currentColor"/>
        <line x1="20.5" y1="16.2" x2="27.5" y2="16.2" stroke="currentColor" stroke-width="2.2" stroke-linecap="round"/>
        <path d="M42.5 2.5 L43.4 5.1 L46 6 L43.4 6.9 L42.5 9.5 L41.6 6.9 L39 6 L41.6 5.1 Z" fill="#38bdf8"/>
        "##,
        alt_body: None,
    },
    Face {
        name: "任务完成",
        group: "工作",
        body: r##"
        <path d="M13.5 4.2 L15 8.5 L19.2 10 L15 11.5 L13.5 15.8 L12 11.5 L7.8 10 L12 8.5 Z" fill="#fbbf24"/>
        <path d="M34.5 4.2 L36 8.5 L40.2 10 L36 11.5 L34.5 15.8 L33 11.5 L28.8 10 L33 8.5 Z" fill="#fbbf24"/>
        <path d="M19.5 15.5 Q24 19.5 28.5 15.5" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" fill="none"/>
        "##,
        alt_body: None,
    },
    Face {
        name: "卡住报错",
        group: "工作",
        body: r##"
        <path d="M10.5 6.5 L16.5 12.5 M16.5 6.5 L10.5 12.5" stroke="#f87171" stroke-width="2.4" stroke-linecap="round"/>
        <path d="M31.5 6.5 L37.5 12.5 M37.5 6.5 L31.5 12.5" stroke="#f87171" stroke-width="2.4" stroke-linecap="round"/>
        <line x1="20" y1="16.5" x2="28" y2="16.5" stroke="currentColor" stroke-width="2.1" stroke-linecap="round"/>
        "##,
        alt_body: None,
    },
    Face {
        name: "搞钱入账",
        group: "工资",
        body: r##"
        <path d="M10.6 6.5l2.4 3 2.4-3M13 9.5v4.2M11 10.4h4M11 12h4" fill="none" stroke="#fbbf24" stroke-width="1.15" stroke-linecap="round"/>
        <path d="M32.1 6.5l2.4 3 2.4-3M34.5 9.5v4.2M32.5 10.4h4M32.5 12h4" fill="none" stroke="#fbbf24" stroke-width="1.15" stroke-linecap="round"/>
        <path d="M19.5 15.8 Q24 19.8 28.5 15.8" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" fill="none"/>
        "##,
        alt_body: None,
    },
    Face {
        name: "摸鱼划水",
        group: "工资",
        body: r##"
        <path d="M9.5 8.5 H16.5 V11.5" stroke="currentColor" stroke-width="2.3" stroke-linecap="round" stroke-linejoin="round" fill="none"/>
        <path d="M30.5 8.5 H37.5 V11.5" stroke="currentColor" stroke-width="2.3" stroke-linecap="round" stroke-linejoin="round" fill="none"/>
        <path d="M20 15.8 Q24.5 18.2 28.5 14.8" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" fill="none"/>
        "##,
        alt_body: None,
    },
    Face {
        name: "下班狂欢",
        group: "工资",
        body: r##"
        <path d="M9.5 11 Q13.5 5 17.5 11" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" fill="none"/>
        <path d="M30.5 11 Q34.5 5 38.5 11" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" fill="none"/>
        <path d="M19.5 14.2 H28.5 Q24 21 19.5 14.2 Z" fill="currentColor"/>
        <circle cx="6" cy="6" r="1.5" fill="#fb7185"/>
        <circle cx="42" cy="5.5" r="1.5" fill="#38bdf8"/>
        "##,
        alt_body: None,
    },
    Face {
        name: "晴朗墨镜",
        group: "天气",
        body: r##"
        <g>
          <rect x="7.5" y="5.5" width="13" height="7.5" rx="2.5" fill="currentColor"/>
          <rect x="27.5" y="5.5" width="13" height="7.5" rx="2.5" fill="currentColor"/>
          <line x1="20.5" y1="8.2" x2="27.5" y2="8.2" stroke="currentColor" stroke-width="2"/>
          <line x1="11" y1="7" x2="14.5" y2="11.5" stroke="#fbbf24" stroke-width="1.6" stroke-linecap="round"/>
        </g>
        <path d="M20.5 16.5 Q24.5 18.5 28 15.8" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" fill="none"/>
        "##,
        alt_body: Some(
            r##"
        <g>
          <rect x="7.5" y="5.5" width="13" height="7.5" rx="2.5" fill="currentColor"/>
          <rect x="27.5" y="5.5" width="13" height="7.5" rx="2.5" fill="currentColor"/>
          <line x1="20.5" y1="8.2" x2="27.5" y2="8.2" stroke="currentColor" stroke-width="2"/>
          <line x1="31.5" y1="7" x2="35" y2="11.5" stroke="#fbbf24" stroke-width="1.6" stroke-linecap="round"/>
        </g>
        <path d="M20.5 16.5 Q24.5 18.5 28 15.8" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" fill="none"/>
        "##,
        ),
    },
    Face {
        name: "下雨郁闷",
        group: "天气",
        body: r##"
        <rect x="11.5" y="6.8" width="4.6" height="6.8" rx="2.3" fill="currentColor"/>
        <rect x="31.9" y="6.8" width="4.6" height="6.8" rx="2.3" fill="currentColor"/>
        <line x1="20" y1="16.5" x2="28" y2="16.5" stroke="currentColor" stroke-width="2.1" stroke-linecap="round"/>
        <path d="M42.5 4.2 C42.5 4.2 44.5 7.2 44.5 8.6 A2 2 0 1 1 40.5 8.6 C40.5 7.2 42.5 4.2 42.5 4.2 Z" fill="#38bdf8"/>
        "##,
        alt_body: Some(
            r##"
        <rect x="11.5" y="6.8" width="4.6" height="6.8" rx="2.3" fill="currentColor"/>
        <rect x="31.9" y="6.8" width="4.6" height="6.8" rx="2.3" fill="currentColor"/>
        <line x1="20" y1="16.5" x2="28" y2="16.5" stroke="currentColor" stroke-width="2.1" stroke-linecap="round"/>
        <path d="M42.5 7.2 C42.5 7.2 44.5 10.2 44.5 11.6 A2 2 0 1 1 40.5 11.6 C40.5 10.2 42.5 7.2 42.5 7.2 Z" fill="#38bdf8"/>
        "##,
        ),
    },
    Face {
        name: "降温发抖",
        group: "天气",
        body: r##"
        <rect x="11.5" y="6.5" width="4.6" height="6.8" rx="2.3" fill="#7dd3fc"/>
        <rect x="31.9" y="6.5" width="4.6" height="6.8" rx="2.3" fill="#7dd3fc"/>
        <path d="M18.5 16.5 L20.5 14.8 L22.5 16.5 L24.5 14.8 L26.5 16.5 L28.5 14.8" stroke="#7dd3fc" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" fill="none"/>
        "##,
        alt_body: None,
    },
    Face {
        name: "充电回血",
        group: "系统",
        body: r##"
        <path d="M10 11 Q13.5 6.5 17 11" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" fill="none"/>
        <path d="M31 11 Q34.5 6.5 38 11" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" fill="none"/>
        <path d="M19.5 15.2 Q24 19 28.5 15.2" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" fill="none"/>
        <path d="M43 3 L39.5 9.5 H42.5 L41 15 L45.5 8 H42.5 Z" fill="#34d399"/>
        "##,
        alt_body: None,
    },
    Face {
        name: "额度/电量告急",
        group: "系统",
        body: r##"
        <circle cx="13.5" cy="9.5" r="2.8" fill="#fbbf24"/>
        <circle cx="34.5" cy="9.5" r="2.8" fill="#fbbf24"/>
        <path d="M21 17.5 L24 13.5 L27 17.5 Z" stroke="#fbbf24" stroke-width="1.9" stroke-linejoin="round" fill="none"/>
        <path d="M42 5.5 C42 5.5 43.8 8 43.8 9.2 A1.8 1.8 0 1 1 40.2 9.2 C40.2 8 42 5.5 42 5.5 Z" fill="#38bdf8"/>
        "##,
        alt_body: None,
    },
    Face {
        name: "置物张嘴",
        group: "系统",
        body: r##"
        <circle cx="12.5" cy="9" r="3.1" fill="currentColor"/>
        <circle cx="35.5" cy="9" r="3.1" fill="currentColor"/>
        <ellipse cx="24" cy="15.5" rx="4.4" ry="5" stroke="currentColor" stroke-width="2.2" fill="none"/>
        "##,
        alt_body: None,
    },
    Face {
        name: "新消息/验证码",
        group: "系统",
        body: r##"
        <rect x="11" y="5.5" width="5" height="8" rx="2.5" fill="currentColor"/>
        <rect x="32" y="5.5" width="5" height="8" rx="2.5" fill="currentColor"/>
        <path d="M20.5 15.8 Q24 18.6 27.5 15.8" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" fill="none"/>
        <rect x="41.5" y="4" width="2.4" height="6.5" rx="1.2" fill="#f97316"/>
        <circle cx="42.7" cy="13.2" r="1.3" fill="#f97316"/>
        "##,
        alt_body: None,
    },
    Face {
        name: "打哈欠",
        group: "陪伴",
        body: r##"
        <path d="M10 9.8 Q13.5 7.4 17 9.8" stroke="currentColor" stroke-width="2.3" stroke-linecap="round" fill="none"/>
        <path d="M31 9.8 Q34.5 7.4 38 9.8" stroke="currentColor" stroke-width="2.3" stroke-linecap="round" fill="none"/>
        <ellipse cx="24" cy="16.2" rx="3.4" ry="4.2" fill="currentColor"/>
        <circle cx="17.8" cy="12.2" r="1.15" fill="#93c5fd"/>
        "##,
        alt_body: None,
    },
    Face {
        name: "吃瓜陪看",
        group: "陪伴",
        body: r##"
        <rect x="10.5" y="6" width="5.8" height="7.6" rx="2.9" fill="currentColor"/>
        <rect x="31.7" y="6" width="5.8" height="7.6" rx="2.9" fill="currentColor"/>
        <circle cx="14.6" cy="8.2" r="1.15" fill="#38bdf8"/>
        <circle cx="35.8" cy="8.2" r="1.15" fill="#38bdf8"/>
        <path d="M21 16.2 Q24 18.4 27 16.2" stroke="currentColor" stroke-width="2.0" stroke-linecap="round" fill="none"/>
        "##,
        alt_body: None,
    },
    Face {
        name: "伸懒腰",
        group: "陪伴",
        body: r##"
        <path d="M10 10.6 Q13.5 13.8 17 10.6" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" fill="none"/>
        <path d="M31 10.6 Q34.5 13.8 38 10.6" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" fill="none"/>
        <path d="M20 15.6 Q24 19.2 28 15.6" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" fill="none"/>
        <path d="M6.2 7.5 Q4.8 10.2 6.6 13" stroke="#34d399" stroke-width="1.6" stroke-linecap="round" fill="none"/>
        <path d="M41.8 7.5 Q43.2 10.2 41.4 13" stroke="#34d399" stroke-width="1.6" stroke-linecap="round" fill="none"/>
        "##,
        alt_body: None,
    },
    Face {
        name: "发呆放空",
        group: "陪伴",
        body: r##"
        <rect x="9.5" y="5" width="4.8" height="7.4" rx="2.4" fill="currentColor"/>
        <rect x="30.5" y="5" width="4.8" height="7.4" rx="2.4" fill="currentColor"/>
        <path d="M21 16.4 Q24 15.8 27 16.6" stroke="currentColor" stroke-width="2.0" stroke-linecap="round" fill="none"/>
        <circle cx="39.5" cy="9.2" r="1.1" fill="#a5b4fc"/>
        <circle cx="43.2" cy="5.6" r="1.8" fill="#818cf8"/>
        "##,
        alt_body: None,
    },
    Face {
        name: "单眼眨眼",
        group: "陪伴",
        body: r##"
        <rect x="11" y="5.5" width="5" height="8.2" rx="2.5" fill="currentColor"/>
        <path d="M30.8 10.8 Q34.5 6.2 38.2 10.8" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" fill="none"/>
        <path d="M19.8 15.5 Q24.2 19.2 28.6 14.8" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" fill="none"/>
        <path d="M42.5 3.2 L43.2 5 L45 5.7 L43.2 6.4 L42.5 8.2 L41.8 6.4 L40 5.7 L41.8 5 Z" fill="#fbbf24"/>
        "##,
        alt_body: None,
    },
    Face {
        name: "爱心眼",
        group: "陪伴",
        body: r##"
        <path d="M10.2 8.2 C10.2 6.0 13.5 6.0 13.5 8.2 C13.5 6.0 16.8 6.0 16.8 8.2 C16.8 10.8 13.5 13.2 13.5 13.2 C13.5 13.2 10.2 10.8 10.2 8.2 Z" fill="#fb7185"/>
        <path d="M31.2 8.2 C31.2 6.0 34.5 6.0 34.5 8.2 C34.5 6.0 37.8 6.0 37.8 8.2 C37.8 10.8 34.5 13.2 34.5 13.2 C34.5 13.2 31.2 10.8 31.2 8.2 Z" fill="#fb7185"/>
        <path d="M19.5 15.2 Q24 19.8 28.5 15.2" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" fill="none"/>
        "##,
        alt_body: Some(
            r##"
        <path d="M9.8 7.8 C9.8 5.4 13.5 5.4 13.5 7.8 C13.5 5.4 17.2 5.4 17.2 7.8 C17.2 10.8 13.5 13.5 13.5 13.5 C13.5 13.5 9.8 10.8 9.8 7.8 Z" fill="#fb7185"/>
        <path d="M30.8 7.8 C30.8 5.4 34.5 5.4 34.5 7.8 C34.5 5.4 38.2 5.4 38.2 7.8 C38.2 10.8 34.5 13.5 34.5 13.5 C34.5 13.5 30.8 10.8 30.8 7.8 Z" fill="#fb7185"/>
        <path d="M19.5 15.0 Q24 20.0 28.5 15.0" stroke="currentColor" stroke-width="2.3" stroke-linecap="round" fill="none"/>
        "##,
        ),
    },
    Face {
        name: "震惊瞪眼",
        group: "陪伴",
        body: r##"
        <circle cx="13.5" cy="9.5" r="4.0" stroke="currentColor" stroke-width="2.1" fill="none"/>
        <circle cx="13.5" cy="9.5" r="1.4" fill="currentColor"/>
        <circle cx="34.5" cy="9.5" r="4.0" stroke="currentColor" stroke-width="2.1" fill="none"/>
        <circle cx="34.5" cy="9.5" r="1.4" fill="currentColor"/>
        <ellipse cx="24" cy="17.2" rx="2.4" ry="2.8" stroke="currentColor" stroke-width="2.0" fill="none"/>
        "##,
        alt_body: None,
    },
    Face {
        name: "得意挑眉",
        group: "陪伴",
        body: r##"
        <path d="M10 8.5 H17" stroke="currentColor" stroke-width="2.3" stroke-linecap="round"/>
        <circle cx="13.5" cy="11.2" r="2.0" fill="currentColor"/>
        <path d="M30.5 6.8 Q34.5 4.8 38.5 7.6" stroke="currentColor" stroke-width="2.0" stroke-linecap="round" fill="none"/>
        <rect x="32.2" y="8.2" width="4.6" height="5.4" rx="2.3" fill="currentColor"/>
        <path d="M20 16.4 Q24.8 18.6 29 14.5" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" fill="none"/>
        "##,
        alt_body: None,
    },
    face!("突然吓一跳", "日常", big, o, shock),
    face!("无语凝噎", "日常", flat, line, dots),
    face!("摇滚狂热", "音乐", angry, open, note),
    face!("抒情陶醉", "音乐", closed, smile, note),
    face!("打碟电音", "音乐", shades, smile, bolt),
    face!("伤感情歌", "音乐", sad, frown, tear),
    face!("静音捂耳", "音乐", cross, line, none),
    face!("重低音震动", "音乐", big, o, note),
    face!("灵感乍现", "AI", star, open, bulb),
    face!("夸夸鼓励", "AI", arc, smile, spark),
    face!("满头问号", "AI", asym, wave, question),
    face!("专注倾听", "AI", big, smile, wave_ring),
    face!("数据扫描", "AI", visor, line, dots),
    face!("得意洋洋", "AI", smug, open, spark),
    face!("老板来了", "工作", big, line, sweat),
    face!("熬夜加班", "工作", tired, frown, sweat),
    face!("续命咖啡", "工作", big, smile, steam),
    face!("需求爆炸", "工作", spiral, o, bolt),
    face!("雷暴预警", "天气", big, o, bolt),
    face!("冬日飘雪", "天气", arc, o, snow),
    face!("酷暑融化", "天气", flat, wave, sweat),
    face!("大风吹乱", "天气", squint, o, wind),
    face!("静谧星空", "天气", closed, smile, moon),
    face!("嚼文件入库", "系统", arc, wave, spark),
    face!("断网失联", "系统", cross, frown, question),
    face!("隐私保护", "系统", visor, line, shield),
    face!("靠近警惕", "避让", up, line, sweat),
    face!("侧身避让", "避让", side, o, wind),
    face!("委屈被挤", "避让", squint, wave, sweat),
    face!("回位舒气", "避让", arc, o, sweat),
    face!("努力顶出", "避让", angry, frown, sweat),
    face!("全神贯注", "游戏", angry, line, none),
    face!("大吉大利", "游戏", star, open, spark),
    face!("遗憾落败", "游戏", cross, frown, tear),
    face!("全场 MVP", "游戏", shades, open, spark),
    face!("延迟飙高", "游戏", spiral, line, question),
    face!("猫猫卖萌", "彩蛋", dot, cat, blush),
    face!("调皮幽灵", "彩蛋", big, wave, none),
    face!("外星信号", "彩蛋", visor, o, wave_ring),
    face!("天使光环", "彩蛋", arc, smile, halo),
];
