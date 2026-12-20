use std::net::Ipv4Addr;

/// FBI Remote Install message: u32 big-endian length, then one URL per line.
pub fn build(host: Ipv4Addr, http_port: u16, names: &[String]) -> Vec<u8> {
    let body: String = names
        .iter()
        .map(|n| format!("http://{host}:{http_port}/{}\n", crate::urlenc::quote(n)))
        .collect();
    let mut out = (body.len() as u32).to_be_bytes().to_vec();
    out.extend_from_slice(body.as_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_length_prefixed_url_list() {
        let names = vec!["a b.cia".to_string(), "c.cia".to_string()];
        let out = build(Ipv4Addr::new(192, 168, 1, 5), 8080, &names);
        let body = b"http://192.168.1.5:8080/a%20b.cia\nhttp://192.168.1.5:8080/c.cia\n";
        assert_eq!(&out[..4], (body.len() as u32).to_be_bytes());
        assert_eq!(&out[4..], body);
    }
}
