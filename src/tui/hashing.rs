//! Hash-verification logic shared by the prompt-based UI and the wizard:
//! turning what the user supplied into a concrete check, starting the hashing
//! workflow, and judging its result.

use std::{path::Path, sync::Arc};

use itertools::Itertools as _;

use crate::{
    codec::{
        compression::CompressionFormat,
        hash::{HashAlg, find_hash_in_standard_files, find_hash_in_user_file, parse_hash_input},
    },
    facade::{
        Orchestrator, OrchestratorExt,
        watch::Watch,
        workflow::hash::{HashWorkflow, HashingError, HashingState},
    },
    tui::cli::HashOf,
    util::runtime::RemoteSpawn,
};

/// Everything needed to verify an image against an expected hash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HashCheck {
    /// The digest the image is supposed to have.
    pub expected_hash: Vec<u8>,
    /// The algorithm that produced it.
    pub alg: HashAlg,
    /// How to decompress the file before hashing it.
    /// [`CompressionFormat::Identity`] hashes the file as it is on disk.
    pub hasher_compression: CompressionFormat,
}

impl HashCheck {
    /// The hashing workflow that computes the actual digest of `image`.
    pub fn workflow(&self, image: &Path) -> HashWorkflow {
        HashWorkflow {
            file: image.to_owned(),
            alg: self.alg,
            compression: self.hasher_compression,
        }
    }

    /// Compare the digest that was actually computed with the expected one.
    pub fn judge(&self, actual: &[u8]) -> HashVerdict {
        if actual == self.expected_hash {
            HashVerdict::Match
        } else {
            HashVerdict::Mismatch {
                expected: base16::encode_lower(&self.expected_hash),
                actual: base16::encode_lower(actual),
            }
        }
    }
}

/// Outcome of comparing an image's digest with the expected one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HashVerdict {
    /// The image has the expected digest.
    Match,
    /// The image has a different digest. Both are given in lowercase hex.
    Mismatch {
        /// What the user or the hash file said the digest should be.
        expected: String,
        /// What the image actually hashes to.
        actual: String,
    },
}

/// An expected digest read from a hash file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HashFromFile {
    /// Name of the hash file, for display.
    pub file_name: String,
    /// The algorithms the digest could belong to.
    pub algs: Vec<HashAlg>,
    /// The digest listed for the image.
    pub expected_hash: Vec<u8>,
}

impl HashFromFile {
    /// Look next to `image` for a conventionally named hash file (such as
    /// `SHA256SUMS` or `<image>.sha256`) that lists the image.
    pub fn discover(image: &Path) -> Option<Self> {
        let (algs, file_name, expected_hash) = find_hash_in_standard_files(image)?;
        Some(Self {
            file_name,
            algs,
            expected_hash,
        })
    }

    /// Look up `image` in the hash file the user pointed at.
    pub fn from_user_file(image: &Path, hash_file: &Path) -> Option<Self> {
        let (algs, file_name, expected_hash) = find_hash_in_user_file(image, hash_file)?;
        Some(Self {
            file_name: file_name.to_owned(),
            algs,
            expected_hash,
        })
    }
}

/// Parse a hash the user typed and settle on its algorithm.
///
/// Accepts the same forms as [`parse_hash_input`]. Fails with a message meant
/// for the user if the text is not a hash or if more than one algorithm
/// produces digests of that length.
pub fn parse_unambiguous_hash(input: &str) -> Result<(HashAlg, Vec<u8>), String> {
    match parse_hash_input(input) {
        Ok((algs, expected_hash)) => match algs.as_slice() {
            [alg] => Ok((*alg, expected_hash)),
            _ => Err(format!(
                "Ambiguous hash algorithm! Could be one of: {}. Please specify by prepending \
                 [alg]- to your hash.",
                algs.iter().format(", ")
            )),
        },
        Err(e) => Err(e.to_string()),
    }
}

/// How the hasher must treat the file, given the image's compression and what
/// the expected hash was calculated from.
pub fn hasher_compression(image: CompressionFormat, hash_of: HashOf) -> CompressionFormat {
    match hash_of {
        HashOf::Raw => image,
        HashOf::Compressed => CompressionFormat::Identity,
    }
}

/// Start hashing and wait until the workflow is running.
///
/// Returns a handle for watching its progress, or the error if it failed
/// straight away (for example because the file could not be opened). Blocks
/// the calling thread, so it must not be called from the async runtime.
pub fn start_hashing(
    runtime: impl RemoteSpawn,
    orc: Arc<impl Orchestrator<HashWorkflow> + Send + Sync + 'static>,
    workflow: HashWorkflow,
) -> Result<Watch<HashingState>, Arc<HashingError>> {
    runtime
        .spawn(move || async move { orc.start_workflow_checked(workflow).await })
        .blocking_recv()
        .expect("unexpectedly dropped!")
        .map_err(|(_, err)| err)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHA256_HEX: &str = "531a1557d205e09358e16fc4d79911ae4b9e28984bf10dbd7ab42d39f6a10713";

    #[test]
    fn parses_plain_and_prefixed_hashes() {
        let expected = base16::decode(SHA256_HEX).unwrap();
        assert_eq!(
            parse_unambiguous_hash(SHA256_HEX),
            Ok((HashAlg::Sha256, expected.clone()))
        );
        assert_eq!(
            parse_unambiguous_hash(&format!("sha256-{SHA256_HEX}")),
            Ok((HashAlg::Sha256, expected))
        );
        assert!(parse_unambiguous_hash("not a hash").is_err());
        assert!(parse_unambiguous_hash("").is_err());
    }

    #[test]
    fn hash_of_decides_whether_the_hasher_decompresses() {
        use CompressionFormat::*;
        assert_eq!(hasher_compression(Xz, HashOf::Raw), Xz);
        assert_eq!(hasher_compression(Xz, HashOf::Compressed), Identity);
        assert_eq!(hasher_compression(Identity, HashOf::Raw), Identity);
    }

    #[test]
    fn judge_reports_both_digests_on_mismatch() {
        let check = HashCheck {
            expected_hash: vec![0xab, 0xcd],
            alg: HashAlg::Md5,
            hasher_compression: CompressionFormat::Identity,
        };
        assert_eq!(check.judge(&[0xab, 0xcd]), HashVerdict::Match);
        assert_eq!(
            check.judge(&[0x01, 0x02]),
            HashVerdict::Mismatch {
                expected: "abcd".into(),
                actual: "0102".into()
            }
        );
    }
}
