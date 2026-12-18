//! 和音とスケール：`c4'm7`、`<...>`、`scale(a3, minor)`、`chords("Am7 D7")` の中身。

/// 和音の種類 → 根音からの半音
pub const CHORDS: &[(&str, &[i32])] = &[
    ("maj", &[0, 4, 7]),
    ("m", &[0, 3, 7]),
    ("dim", &[0, 3, 6]),
    ("aug", &[0, 4, 8]),
    ("sus2", &[0, 2, 7]),
    ("sus4", &[0, 5, 7]),
    ("5", &[0, 7]),
    ("6", &[0, 4, 7, 9]),
    ("m6", &[0, 3, 7, 9]),
    ("69", &[0, 4, 7, 9, 14]),
    ("7", &[0, 4, 7, 10]),
    ("maj7", &[0, 4, 7, 11]),
    ("m7", &[0, 3, 7, 10]),
    ("mmaj7", &[0, 3, 7, 11]),
    ("dim7", &[0, 3, 6, 9]),
    ("m7b5", &[0, 3, 6, 10]),
    ("aug7", &[0, 4, 8, 10]),
    ("7sus4", &[0, 5, 7, 10]),
    ("add9", &[0, 4, 7, 14]),
    ("madd9", &[0, 3, 7, 14]),
    ("9", &[0, 4, 7, 10, 14]),
    ("maj9", &[0, 4, 7, 11, 14]),
    ("m9", &[0, 3, 7, 10, 14]),
    ("7b9", &[0, 4, 7, 10, 13]),
    ("7#9", &[0, 4, 7, 10, 15]),
    ("11", &[0, 4, 7, 10, 14, 17]),
    ("m11", &[0, 3, 7, 10, 14, 17]),
    ("13", &[0, 4, 7, 10, 14, 21]),
    ("maj13", &[0, 4, 7, 11, 14, 21]),
    ("m13", &[0, 3, 7, 10, 14, 21]),
];

/// スケール → 1 オクターブ分の、根音からの半音
pub const SCALES: &[(&str, &[i32])] = &[
    ("major", &[0, 2, 4, 5, 7, 9, 11]),
    ("ionian", &[0, 2, 4, 5, 7, 9, 11]),
    ("minor", &[0, 2, 3, 5, 7, 8, 10]),
    ("natural_minor", &[0, 2, 3, 5, 7, 8, 10]),
    ("aeolian", &[0, 2, 3, 5, 7, 8, 10]),
    ("harmonic_minor", &[0, 2, 3, 5, 7, 8, 11]),
    ("melodic_minor", &[0, 2, 3, 5, 7, 9, 11]),
    ("dorian", &[0, 2, 3, 5, 7, 9, 10]),
    ("phrygian", &[0, 1, 3, 5, 7, 8, 10]),
    ("lydian", &[0, 2, 4, 6, 7, 9, 11]),
    ("mixolydian", &[0, 2, 4, 5, 7, 9, 10]),
    ("locrian", &[0, 1, 3, 5, 6, 8, 10]),
    ("major_pentatonic", &[0, 2, 4, 7, 9]),
    ("minor_pentatonic", &[0, 3, 5, 7, 10]),
    ("blues", &[0, 3, 5, 6, 7, 10]),
    ("whole_tone", &[0, 2, 4, 6, 8, 10]),
    ("chromatic", &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]),
];

pub fn chord(quality: &str) -> Result<&'static [i32], String> {
    CHORDS.iter().find(|(n, _)| *n == quality).map(|(_, v)| *v).ok_or_else(|| {
        let hint = closest(quality, CHORDS.iter().map(|(n, _)| *n)).map(|n| format!(" (did you mean '{n}'?)")).unwrap_or_default();
        format!("unknown chord '{quality}'{hint}; known: {}", CHORDS.iter().map(|(n, _)| *n).collect::<Vec<_>>().join(" "))
    })
}

pub fn scale(name: &str) -> Result<&'static [i32], String> {
    SCALES.iter().find(|(n, _)| *n == name).map(|(_, v)| *v).ok_or_else(|| {
        let hint = closest(name, SCALES.iter().map(|(n, _)| *n)).map(|n| format!(" (did you mean '{n}'?)")).unwrap_or_default();
        format!("unknown scale '{name}'{hint}; known: {}", SCALES.iter().map(|(n, _)| *n).collect::<Vec<_>>().join(" "))
    })
}

/// 和音の音（MIDI 番号）
pub fn chord_notes(root: i32, quality: &str) -> Result<Vec<i32>, String> {
    Ok(chord(quality)?.iter().map(|i| root + i).collect())
}

/// スケールの音：根音から `octaves` オクターブ分（上の根音は含まない）
pub fn scale_notes(root: i32, name: &str, octaves: u32) -> Result<Vec<i32>, String> {
    let s = scale(name)?;
    Ok((0..octaves as i32).flat_map(|o| s.iter().map(move |i| root + 12 * o + i)).collect())
}

/// `chords("Am7 D7 | Gmaj7 ~")` の 1 語：`F#m7`、`Bbmaj7`、`C`（メジャー）。休みは None
pub fn parse_chord_word(word: &str, octave: i32) -> Result<Option<Vec<i32>>, String> {
    if word == "~" {
        return Ok(None);
    }
    let b = word.as_bytes();
    let pc = match b[0] {
        b'C' => 0,
        b'D' => 2,
        b'E' => 4,
        b'F' => 5,
        b'G' => 7,
        b'A' => 9,
        b'B' => 11,
        _ => return Err(format!("'{word}': a chord starts with a capital note name (C D E F G A B)")),
    };
    let (acc, rest) = match b.get(1) {
        Some(b'#') => (1, &word[2..]),
        Some(b'b') => (-1, &word[2..]),
        _ => (0, &word[1..]),
    };
    if rest.contains('/') {
        return Err(format!("'{word}': slash chords are not supported yet"));
    }
    let root = 12 * (octave + 1) + pc + acc;
    let q = if rest.is_empty() { "maj" } else { rest };
    chord_notes(root, q).map(Some).map_err(|e| format!("'{word}': {e}"))
}

/// 一番近い名前（編集距離 2 以内）
fn closest<'a>(word: &str, names: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    names.map(|n| (dist(word, n), n)).filter(|(d, _)| *d <= 2).min_by_key(|(d, _)| *d).map(|(_, n)| n)
}

fn dist(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut cur = vec![i; b.len() + 1];
        for j in 1..=b.len() {
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + usize::from(a[i - 1] != b[j - 1]));
        }
        prev = cur;
    }
    prev[b.len()]
}
