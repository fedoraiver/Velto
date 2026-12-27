//! Narrow source edits keep comments, CRLF, property order and untouched blocks byte-for-byte.
pub fn property(source: &mut String, track_line: Option<usize>, key: &str, value: &str) {
    let mut offset = 0;
    let mut insert_at = 0;
    for (i, line) in source.split_inclusive('\n').enumerate() {
        if i < track_line.unwrap_or_default() {
            offset += line.len();
            insert_at = offset;
            continue;
        }
        let body = line.trim_start();
        let mut words = body.split("//").next().unwrap().split_whitespace();
        match words.next() {
            Some("end") if track_line.is_some() => break,
            Some(k) if k == key => {
                let old = body[k.len()..].trim_start();
                let start = offset + line.len() - old.len();
                let len = old
                    .split("//")
                    .next()
                    .unwrap()
                    .split_whitespace()
                    .next()
                    .unwrap()
                    .len();
                source.replace_range(start..start + len, value);
                return;
            }
            _ => offset += line.len(),
        }
    }
    let newline = if source.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    source.insert_str(insert_at, &format!("  {key} {value}{newline}"));
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn adjacent_comments_preserved_at_values_and_block_boundaries() {
        let mut text = "tempo 110//test\ntrack a \"A\"\nend//A\ntrack b \"B\"\n  mute false\nend\n"
            .to_string();
        property(&mut text, None, "tempo", "122");
        property(&mut text, Some(2), "mute", "true");
        assert_eq!(
            text,
            "tempo 122//test\ntrack a \"A\"\n  mute true\nend//A\ntrack b \"B\"\n  mute false\nend\n"
        );
    }
    #[test]
    fn scoped_updates_preserve_source() {
        let mut text = "// tempo 50\r\ntempo \t120 // ok\r\ntrack x \"x\"\r\nend\r\ntrack y \"y\"\r\n  gain 7\r\nend\r\n".to_string();
        property(&mut text, None, "tempo", "108");
        property(&mut text, Some(3), "gain", "-6");
        property(&mut text, Some(3), "gain", "-7");
        assert_eq!(
            text,
            "// tempo 50\r\ntempo \t108 // ok\r\ntrack x \"x\"\r\n  gain -7\r\nend\r\ntrack y \"y\"\r\n  gain 7\r\nend\r\n"
        );
    }
}
