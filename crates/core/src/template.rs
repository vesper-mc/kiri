/// Replaces every `${key}` that `lookup` knows; unknown placeholders stay as written.
pub fn substitute<'a>(template: &str, lookup: impl Fn(&str) -> Option<&'a str>) -> String {
    let mut result = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find("${") {
        let Some(length) = rest[start + 2..].find('}') else {
            break;
        };
        let placeholder_end = start + 2 + length + 1;
        result.push_str(&rest[..start]);
        match lookup(&rest[start + 2..placeholder_end - 1]) {
            Some(value) => result.push_str(value),
            None => result.push_str(&rest[start..placeholder_end]),
        }
        rest = &rest[placeholder_end..];
    }

    result.push_str(rest);
    result
}
