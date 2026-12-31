//! Signed driver files built into the program.

use sha2::{Digest, Sha256};

use crate::inf::Version;

pub struct File {
    pub path: &'static str,
    pub data: &'static [u8],
    sha256: &'static str,
}

/// One driver package, unchanged from the vendor's release.
pub struct Bundle {
    pub name: &'static str,
    pub inf: &'static str,
    /// `CatalogFile` of the INF. Identifies the driver whatever its version.
    pub catalog: &'static str,
    pub version: Version,
    pub files: &'static [File],
}

impl Bundle {
    pub fn inf_sha256(&self) -> &'static str {
        self.files[0].sha256
    }

    /// Checks every file against the recorded checksum.
    pub fn is_intact(&self) -> bool {
        self.files
            .iter()
            .all(|file| sha256(file.data) == file.sha256)
    }
}

pub fn sha256(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

macro_rules! file {
    ($dir:literal, $path:literal, $sha256:literal) => {
        File {
            path: $path,
            data: include_bytes!(concat!("../drivers/", $dir, "/", $path)),
            sha256: $sha256,
        }
    };
}

/// Filter DsHidMini needs to start and to switch modes without a replug.
pub static IGFILTER: Bundle = Bundle {
    name: "igfilter",
    inf: "igfilter.inf",
    catalog: "igfilter.cat",
    version: Version(1, 3, 0, 0),
    files: &[
        file!(
            "igfilter",
            "igfilter.inf",
            "12d43042dd0573d353702c82fa7e3b740b3c0111e7bb75ee73f09a824606a9f0"
        ),
        file!(
            "igfilter",
            "igfilter.cat",
            "d9cc3c4c8df1e573bfde8f0b944ca1f0022dbf3270833b90f1e107346122469f"
        ),
        file!(
            "igfilter",
            "nssmkig.sys",
            "2109badc89fffb36100c86ec3133d909193d3d3b9de8b8792c26c5e1d73e8933"
        ),
    ],
};

/// Reads the DualShock 3.
pub static DSHIDMINI: Bundle = Bundle {
    name: "DsHidMini",
    inf: "dshidmini.inf",
    catalog: "dshidmini.cat",
    version: Version(3, 28, 0, 2524),
    files: &[
        file!(
            "dshidmini",
            "dshidmini.inf",
            "c7ba2bd7ae2677f4526fbeed0f796a311d4afd86f105270d64d28e83e0eb116e"
        ),
        file!(
            "dshidmini",
            "dshidmini.cat",
            "e464710f1d315e4f95ff2af76ad943e5cec4f4b2ed09e07acc3a922861d96e8f"
        ),
        file!(
            "dshidmini",
            "x64/dshidmini.dll",
            "b46f246e122707a600553fb992fdda4e9dd5a05bb16295fe8c9dd997814f1307"
        ),
        file!(
            "dshidmini",
            "ARM64/dshidmini.dll",
            "baa047e5ffe32cce45e19418d3355b6fc07720ace3c05536fb984fa0ce76e058"
        ),
    ],
};

/// Creates the virtual controller games see.
pub static VIGEMBUS: Bundle = Bundle {
    name: "ViGEmBus",
    inf: "ViGEmBus.inf",
    catalog: "ViGEmBus.cat",
    version: Version(1, 21, 442, 0),
    files: &[
        file!(
            "vigembus",
            "ViGEmBus.inf",
            "4231781a6db9ccf89987839a7b1ea5eed590b70190ad43cb1c7e03a1fb280bf8"
        ),
        file!(
            "vigembus",
            "vigembus.cat",
            "44f7eacb1fc7f61276d508890d9115fca12fe3424afef56d6f975849d7158ff6"
        ),
        file!(
            "vigembus",
            "ViGEmBus.sys",
            "b6d6fa5ca8334368fc366a3e78552efb74eef657061371b2de407aa158b0a11c"
        ),
    ],
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inf;

    #[test]
    fn files_are_the_signed_originals() {
        for bundle in [&IGFILTER, &DSHIDMINI, &VIGEMBUS] {
            assert!(bundle.is_intact(), "{} was changed", bundle.name);
            assert_eq!(bundle.files[0].path, bundle.inf);
        }
    }

    #[test]
    fn descriptions_match_the_inf() {
        for bundle in [&IGFILTER, &DSHIDMINI, &VIGEMBUS] {
            let info = inf::parse(bundle.files[0].data).unwrap();
            assert!(info.catalog.eq_ignore_ascii_case(bundle.catalog));
            assert_eq!(info.version, bundle.version);
        }
    }
}
