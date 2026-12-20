use crate::clipboard::read_text_from_clipboard;
use windows::Win32::System::SystemInformation::GetLocalTime;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExpandedOutput {
    pub text: String,
    /// Number of characters from the end of `text` to move the cursor left, if `{cursor}` was present.
    pub cursor_left_steps: usize,
}

/// Evaluates all dynamic template placeholders inside `template`:
/// `{date}`, `{iso}`, `{time}`, `{datetime}`, `{weekday}`, `{clip}`, `{cursor}`.
pub fn expand_template(template: &str, clipboard_override: Option<&str>) -> ExpandedOutput {
    let (date_tr, date_iso, time_hm, weekday_tr) = current_local_parts();
    let datetime_tr = format!("{date_tr} {time_hm}");

    let mut out = template
        .replace("{datetime}", &datetime_tr)
        .replace("{date}", &date_tr)
        .replace("{iso}", &date_iso)
        .replace("{time}", &time_hm)
        .replace("{weekday}", weekday_tr);

    if out.contains("{clip}") {
        let clip = match clipboard_override {
            Some(c) => c.to_string(),
            None => read_text_from_clipboard().unwrap_or_default(),
        };
        out = out.replace("{clip}", &clip);
    }

    if let Some(pos) = out.find("{cursor}") {
        let before = &out[..pos];
        let after = &out[pos + "{cursor}".len()..];
        let left_steps = after.chars().count();
        let mut combined = String::with_capacity(before.len() + after.len());
        combined.push_str(before);
        combined.push_str(after);
        ExpandedOutput {
            text: combined,
            cursor_left_steps: left_steps,
        }
    } else {
        ExpandedOutput {
            text: out,
            cursor_left_steps: 0,
        }
    }
}

fn current_local_parts() -> (String, String, String, &'static str) {
    unsafe {
        let st = GetLocalTime();
        let date_tr = format!("{:02}.{:02}.{:04}", st.wDay, st.wMonth, st.wYear);
        let date_iso = format!("{:04}-{:02}-{:02}", st.wYear, st.wMonth, st.wDay);
        let time_hm = format!("{:02}:{:02}", st.wHour, st.wMinute);
        let weekday = match st.wDayOfWeek {
            0 => "Pazar",
            1 => "Pazartesi",
            2 => "Salı",
            3 => "Çarşamba",
            4 => "Perşembe",
            5 => "Cuma",
            6 => "Cumartesi",
            _ => "",
        };
        (date_tr, date_iso, time_hm, weekday)
    }
}

/// Checks if the rolling typed buffer ends with any active snippet trigger (longest match first).
pub fn find_matching_snippet<'a>(
    buffer: &str,
    snippets: &'a [crate::storage::Snippet],
) -> Option<&'a crate::storage::Snippet> {
    if buffer.is_empty() {
        return None;
    }

    let mut best: Option<&crate::storage::Snippet> = None;
    let mut best_len = 0usize;

    for s in snippets {
        if !s.enabled || s.trigger.is_empty() || s.content.is_empty() {
            continue;
        }
        if buffer.ends_with(&s.trigger) {
            let tlen = s.trigger.chars().count();
            if tlen > best_len {
                best_len = tlen;
                best = Some(s);
            }
        }
    }

    best
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::Snippet;

    #[test]
    fn expands_cursor_and_clipboard_cleanly() {
        let out = expand_template("[{cursor}]({clip})", Some("https://rust-lang.org"));
        assert_eq!(out.text, "[](https://rust-lang.org)");
        assert_eq!(out.cursor_left_steps, "](https://rust-lang.org)".chars().count());
    }

    #[test]
    fn longest_matching_trigger_wins() {
        let snippets = vec![
            Snippet {
                id: 1,
                trigger: ";m".into(),
                content: "short".into(),
                category: "Genel".into(),
                enabled: true,
                uses: 0,
            },
            Snippet {
                id: 2,
                trigger: ";mail".into(),
                content: "test@example.com".into(),
                category: "İş".into(),
                enabled: true,
                uses: 0,
            },
        ];
        let matched = find_matching_snippet("merhaba ;mail", &snippets).unwrap();
        assert_eq!(matched.id, 2);
    }
}
