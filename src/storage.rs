use std::fs;
use std::path::PathBuf;

pub const CATEGORIES: [&str; 4] = ["Genel", "İş", "Kod", "Tarih"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snippet {
    pub id: u64,
    pub trigger: String,
    pub content: String,
    pub category: String,
    pub enabled: bool,
    pub uses: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppData {
    pub enabled: bool,
    pub total_expansions: u64,
    pub chars_saved: u64,
    pub next_id: u64,
    pub snippets: Vec<Snippet>,
}

impl AppData {
    pub fn default_starter() -> Self {
        let starters = vec![
            (";tarih", "{date}", "Tarih"),
            (";saat", "{time}", "Tarih"),
            (";simdi", "{datetime}", "Tarih"),
            (";gun", "{weekday}, {date}", "Tarih"),
            (";mail", "ad.soyad@ornek.com", "İş"),
            (";iban", "TR00 0000 0000 0000 0000 0000 00", "İş"),
            (";imza", "Saygılarımla,\nYiğit\n{date}", "İş"),
            (";link", "[{cursor}]({clip})", "Kod"),
            (";todo", "// TODO ({iso}): {cursor}", "Kod"),
            (";shrug", "¯\\_(ツ)_/¯", "Genel"),
        ];

        let mut snippets = Vec::new();
        for (i, (trigger, content, cat)) in starters.into_iter().enumerate() {
            snippets.push(Snippet {
                id: (i as u64) + 1,
                trigger: trigger.to_string(),
                content: content.to_string(),
                category: cat.to_string(),
                enabled: true,
                uses: 0,
            });
        }

        Self {
            enabled: true,
            total_expansions: 0,
            chars_saved: 0,
            next_id: (snippets.len() as u64) + 1,
            snippets,
        }
    }

    pub fn add_new(&mut self, category: &str) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        let cat = if CATEGORIES.contains(&category) {
            category.to_string()
        } else {
            "Genel".to_string()
        };
        self.snippets.insert(
            0,
            Snippet {
                id,
                trigger: format!(";yeni{id}"),
                content: String::new(),
                category: cat,
                enabled: true,
                uses: 0,
            },
        );
        id
    }
}

pub fn data_file_path() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("GlassType").join("snippets.json")
}

pub fn load_app_data() -> AppData {
    let path = data_file_path();
    if let Ok(raw) = fs::read_to_string(&path) {
        if let Ok(parsed) = deserialize_app_data(&raw) {
            return parsed;
        }
    }
    let data = AppData::default_starter();
    let _ = save_app_data(&data);
    data
}

pub fn save_app_data(data: &AppData) -> Result<(), String> {
    let path = data_file_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Klasör oluşturulamadı: {e}"))?;
    }
    let json = serialize_app_data(data);
    fs::write(&path, json).map_err(|e| format!("Dosya kaydedilemedi: {e}"))
}

// --- Zero-dependency, full-Unicode JSON serializer & parser ---

fn escape_json_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

pub fn serialize_app_data(data: &AppData) -> String {
    let mut out = String::new();
    out.push_str("{\n");
    out.push_str(&format!("  \"enabled\": {},\n", data.enabled));
    out.push_str(&format!("  \"total_expansions\": {},\n", data.total_expansions));
    out.push_str(&format!("  \"chars_saved\": {},\n", data.chars_saved));
    out.push_str(&format!("  \"next_id\": {},\n", data.next_id));
    out.push_str("  \"snippets\": [\n");
    for (i, s) in data.snippets.iter().enumerate() {
        out.push_str("    {\n");
        out.push_str(&format!("      \"id\": {},\n", s.id));
        out.push_str(&format!("      \"trigger\": {},\n", escape_json_str(&s.trigger)));
        out.push_str(&format!("      \"content\": {},\n", escape_json_str(&s.content)));
        out.push_str(&format!("      \"category\": {},\n", escape_json_str(&s.category)));
        out.push_str(&format!("      \"enabled\": {},\n", s.enabled));
        out.push_str(&format!("      \"uses\": {}\n", s.uses));
        if i + 1 < data.snippets.len() {
            out.push_str("    },\n");
        } else {
            out.push_str("    }\n");
        }
    }
    out.push_str("  ]\n");
    out.push_str("}\n");
    out
}

#[derive(Debug)]
enum JVal {
    Bool(bool),
    Num(u64),
    Str(String),
    Arr(Vec<JVal>),
    Obj(Vec<(String, JVal)>),
    Null,
}

struct Parser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn new(s: &'a str) -> Self {
        Self { bytes: s.as_bytes(), pos: 0 }
    }

    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len() {
            match self.bytes[self.pos] {
                b' ' | b'\n' | b'\r' | b'\t' => self.pos += 1,
                _ => break,
            }
        }
    }

    fn peek(&mut self) -> Option<u8> {
        self.skip_ws();
        self.bytes.get(self.pos).copied()
    }

    fn expect(&mut self, b: u8) -> Result<(), String> {
        self.skip_ws();
        if self.bytes.get(self.pos) == Some(&b) {
            self.pos += 1;
            Ok(())
        } else {
            Err(format!("Beklenen karakter '{}', konum {}", b as char, self.pos))
        }
    }

    fn parse_val(&mut self) -> Result<JVal, String> {
        match self.peek() {
            Some(b'{') => self.parse_obj(),
            Some(b'[') => self.parse_arr(),
            Some(b'"') => self.parse_str().map(JVal::Str),
            Some(b't') => {
                if self.bytes[self.pos..].starts_with(b"true") {
                    self.pos += 4;
                    Ok(JVal::Bool(true))
                } else {
                    Err("Geçersiz true".into())
                }
            }
            Some(b'f') => {
                if self.bytes[self.pos..].starts_with(b"false") {
                    self.pos += 5;
                    Ok(JVal::Bool(false))
                } else {
                    Err("Geçersiz false".into())
                }
            }
            Some(b'n') => {
                if self.bytes[self.pos..].starts_with(b"null") {
                    self.pos += 4;
                    Ok(JVal::Null)
                } else {
                    Err("Geçersiz null".into())
                }
            }
            Some(b'0'..=b'9') => self.parse_num(),
            other => Err(format!("Beklenmeyen token: {:?}", other)),
        }
    }

    fn parse_obj(&mut self) -> Result<JVal, String> {
        self.expect(b'{')?;
        let mut pairs = Vec::new();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(JVal::Obj(pairs));
        }
        loop {
            let k = self.parse_str()?;
            self.expect(b':')?;
            let v = self.parse_val()?;
            pairs.push((k, v));
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    break;
                }
                _ => return Err("Nesne içinde ',' veya '}' bekleniyor".into()),
            }
        }
        Ok(JVal::Obj(pairs))
    }

    fn parse_arr(&mut self) -> Result<JVal, String> {
        self.expect(b'[')?;
        let mut items = Vec::new();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(JVal::Arr(items));
        }
        loop {
            items.push(self.parse_val()?);
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    break;
                }
                _ => return Err("Dizi içinde ',' veya ']' bekleniyor".into()),
            }
        }
        Ok(JVal::Arr(items))
    }

    fn parse_num(&mut self) -> Result<JVal, String> {
        self.skip_ws();
        let start = self.pos;
        while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_digit() {
            self.pos += 1;
        }
        let s = std::str::from_utf8(&self.bytes[start..self.pos]).map_err(|e| e.to_string())?;
        let n = s.parse::<u64>().map_err(|e| e.to_string())?;
        Ok(JVal::Num(n))
    }

    fn parse_str(&mut self) -> Result<String, String> {
        self.expect(b'"')?;
        let mut out = String::new();
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            if b == b'"' {
                self.pos += 1;
                return Ok(out);
            }
            if b == b'\\' {
                self.pos += 1;
                let esc = *self.bytes.get(self.pos).ok_or("Eksik kaçış karakteri")?;
                self.pos += 1;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' => {
                        let hex = std::str::from_utf8(
                            self.bytes
                                .get(self.pos..self.pos + 4)
                                .ok_or("Eksik \\u kaçışı")?,
                        )
                        .map_err(|e| e.to_string())?;
                        self.pos += 4;
                        let code = u32::from_str_radix(hex, 16).map_err(|e| e.to_string())?;
                        if let Some(ch) = char::from_u32(code) {
                            out.push(ch);
                        }
                    }
                    _ => return Err("Desteklenmeyen kaçış".into()),
                }
            } else {
                // Copy full UTF-8 char
                let rest = std::str::from_utf8(&self.bytes[self.pos..])
                    .map_err(|e| e.to_string())?;
                let ch = rest.chars().next().ok_or("Beklenmeyen son")?;
                out.push(ch);
                self.pos += ch.len_utf8();
            }
        }
        Err("Kapanmamış metin".into())
    }
}

fn find_field<'a>(pairs: &'a [(String, JVal)], name: &str) -> Option<&'a JVal> {
    pairs.iter().find(|(k, _)| k == name).map(|(_, v)| v)
}

pub fn deserialize_app_data(raw: &str) -> Result<AppData, String> {
    let mut p = Parser::new(raw);
    let root = p.parse_val()?;
    let JVal::Obj(pairs) = root else {
        return Err("Kök JSON nesnesi bekleniyor".into());
    };

    let enabled = match find_field(&pairs, "enabled") {
        Some(JVal::Bool(b)) => *b,
        _ => true,
    };
    let total_expansions = match find_field(&pairs, "total_expansions") {
        Some(JVal::Num(n)) => *n,
        _ => 0,
    };
    let chars_saved = match find_field(&pairs, "chars_saved") {
        Some(JVal::Num(n)) => *n,
        _ => 0,
    };
    let mut max_id = 0u64;
    let mut snippets = Vec::new();

    if let Some(JVal::Arr(arr)) = find_field(&pairs, "snippets") {
        for item in arr {
            if let JVal::Obj(sp) = item {
                let id = match find_field(sp, "id") {
                    Some(JVal::Num(n)) => *n,
                    _ => max_id + 1,
                };
                max_id = max_id.max(id);
                let trigger = match find_field(sp, "trigger") {
                    Some(JVal::Str(s)) => s.clone(),
                    _ => continue,
                };
                let content = match find_field(sp, "content") {
                    Some(JVal::Str(s)) => s.clone(),
                    _ => String::new(),
                };
                let category = match find_field(sp, "category") {
                    Some(JVal::Str(s)) => s.clone(),
                    _ => "Genel".to_string(),
                };
                let enabled = match find_field(sp, "enabled") {
                    Some(JVal::Bool(b)) => *b,
                    _ => true,
                };
                let uses = match find_field(sp, "uses") {
                    Some(JVal::Num(n)) => *n,
                    _ => 0,
                };
                snippets.push(Snippet {
                    id,
                    trigger,
                    content,
                    category,
                    enabled,
                    uses,
                });
            }
        }
    }

    let next_id = match find_field(&pairs, "next_id") {
        Some(JVal::Num(n)) => (*n).max(max_id + 1),
        _ => max_id + 1,
    };

    Ok(AppData {
        enabled,
        total_expansions,
        chars_saved,
        next_id,
        snippets,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_roundtrip_preserves_turkish_quotes_and_newlines() {
        let mut data = AppData::default_starter();
        data.total_expansions = 42;
        data.chars_saved = 1337;
        data.next_id = 100;
        data.snippets.push(Snippet {
            id: 99,
            trigger: ";özet".into(),
            content: "Satır 1 \"tırnaklı\" \\ ters bölü\nSatır 2: ığüşöçİĞÜŞÖÇ".into(),
            category: "İş".into(),
            enabled: false,
            uses: 7,
        });

        let raw = serialize_app_data(&data);
        let parsed = deserialize_app_data(&raw).expect("deserialize");
        assert_eq!(parsed, data);
    }
}
