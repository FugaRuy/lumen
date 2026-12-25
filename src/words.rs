//! What went wrong, in words for a person instead of for a programmer.

/// "Couldn't reach x.org: error sending request for url (https://x.org/very/long?address)" → "Couldn't reach x.org".
pub fn clear(e: &str) -> String {
    let e = e.trim();
    if !e.contains(" for url (") && !e.contains("error ") && !e.contains("HTTP status") && !e.contains("timed out") { return e.to_string(); }
    let t = crate::re!(r"\s*for url \([^)\s]*\)?").replace_all(e, "");
    let t = crate::re!(r"HTTP status (?:client|server) error \((\d{3})[^)]*\)").replace_all(&t, |c: &regex::Captures| match &c[1] {
        "401" => "it wants you to sign in (401)".into(),
        "403" => "it refuses (403)".into(),
        "404" | "410" => format!("that isn't there any more ({})", &c[1]),
        "429" => "too many questions at once, try again in a few minutes (429)".into(),
        n if n.starts_with('5') => format!("it has a problem of its own, try again later ({n})"),
        n => format!("it answered with number {n}"),
    });
    let t = t.replace("operation timed out", "it took too long to answer").replace("error decoding response body", "its answer couldn't be read").replace("error reading a body from connection", "the connection broke off");
    // After "Couldn't reach x" there's nothing more to say; alone it needs words of its own.
    let t = t.replace(": error sending request", "");
    let t = t.replace("error sending request", "no connection, or the site doesn't answer");
    t.trim().trim_end_matches(':').to_string()
}

/// "Couldn't download: Couldn't reach x.org" says it twice. A long message gets time to be read.
pub fn once(m: &str) -> String {
    let Some((a, b)) = m.split_once(": ").filter(|x| x.0.starts_with("Couldn't ")) else { return m.to_string() };
    if b.starts_with(a) { return b.to_string(); }
    match b.strip_prefix("Couldn't reach ") { Some(rest) => format!("{a}: no answer from {rest}"), None => m.to_string() }
}
pub fn time_to_read(m: &str) -> u64 { (m.chars().count() as u64 * 55).clamp(3000, 9000) }

#[cfg(test)]
mod tests {
    #[test]
    fn in_plain_words() {
        let c = super::clear;
        assert_eq!(c("LibriVox: Couldn't reach archive.org: error sending request for url (https://archive.org/advancedsearch.php?q=a&fl[]=b)"), "LibriVox: Couldn't reach archive.org");
        assert_eq!(c("error sending request for url (https://a.example/)"), "no connection, or the site doesn't answer");
        assert_eq!(c("a.example: HTTP status client error (404 Not Found) for url (https://a.example/x)"), "a.example: that isn't there any more (404)");
        assert_eq!(c("HTTP status server error (503 Service Unavailable) for url (https://a.example/x)"), "it has a problem of its own, try again later (503)");
        assert_eq!(c("Add a title first"), "Add a title first");
        assert_eq!(super::once("Couldn't reach YouTube: Couldn't reach YouTube"), "Couldn't reach YouTube");
        assert_eq!(super::once("Couldn't download: Couldn't reach a.example"), "Couldn't download: no answer from a.example");
        assert_eq!(super::once("Couldn't save it: the disk is full"), "Couldn't save it: the disk is full");
    }
}
