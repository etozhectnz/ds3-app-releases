//! The few INF fields needed to recognise a driver package.

use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(pub u32, pub u32, pub u32, pub u32);

impl Version {
    fn parse(text: &str) -> Option<Self> {
        let mut parts = text.trim().split('.').map(|part| part.parse().ok());
        let mut next = || parts.next().unwrap_or(Some(0));
        Some(Self(next()?, next()?, next()?, next()?))
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}.{}", self.0, self.1, self.2, self.3)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Info {
    pub catalog: String,
    pub version: Version,
}

/// Reads `[Version]`. `None` if the INF has no catalog or version, which
/// never happens in the drivers this program looks for.
pub fn parse(data: &[u8]) -> Option<Info> {
    let text = decode(data);
    let mut in_version = false;
    let (mut catalog, mut version) = (None, None);
    for line in text.lines() {
        let line = line.split(';').next().unwrap_or_default().trim();
        if line.starts_with('[') {
            in_version = line.eq_ignore_ascii_case("[version]");
        } else if let Some((key, value)) = line.split_once('=').filter(|_| in_version) {
            let key = key.trim().to_ascii_lowercase();
            if key == "driverver" {
                version = value.split_once(',').and_then(|(_, v)| Version::parse(v));
            } else if key == "catalogfile" || (key.starts_with("catalogfile.") && catalog.is_none())
            {
                catalog = Some(value.trim().trim_matches('"').to_owned());
            }
        }
    }
    Some(Info {
        catalog: catalog?,
        version: version?,
    })
}

fn decode(data: &[u8]) -> String {
    match data {
        [0xff, 0xfe, rest @ ..] => {
            let units: Vec<u16> = rest
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| u16::from_le_bytes(*pair))
                .collect();
            String::from_utf16_lossy(&units)
        }
        _ => String::from_utf8_lossy(data).into_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const INF: &str = "[Version]\r\nCatalogFile = a.cat ; note\r\nDriverVer=11/10/2011, 0.6.5\r\n[Other]\r\nCatalogFile=b.cat\r\n";

    #[test]
    fn reads_both_encodings() {
        let expected = Info {
            catalog: "a.cat".into(),
            version: Version(0, 6, 5, 0),
        };
        assert_eq!(parse(INF.as_bytes()).as_ref(), Some(&expected));
        let utf16: Vec<u8> = [0xff, 0xfe]
            .into_iter()
            .chain(INF.encode_utf16().flat_map(u16::to_le_bytes))
            .collect();
        assert_eq!(parse(&utf16), Some(expected));
    }

    #[test]
    fn versions_compare_by_number() {
        assert!(Version(1, 21, 442, 0) > Version(1, 17, 333, 0));
    }

    #[test]
    fn rejects_what_is_not_an_inf() {
        assert_eq!(parse(b"\xff\xfe\x00"), None);
        assert_eq!(parse(b"hello"), None);
    }
}
