//! The snapshot and WAL share one atomically replaced file. Each protected
//! transaction names a complete state, so replay only reads the winning
//! state's objects. Keep earlier objects until their frames are retired.
use super::{
    BTreeSet, Digest, MAX_HISTORY, MAX_MANIFEST, MAX_SOURCE, MAX_TOTAL, Manifest, Outcome, PART,
    Sha256, files::OVERHEAD, limit, platform, unavailable,
};
use serde::{Deserialize, Serialize};

const SNAPSHOT: &[u8; 4] = b"VDS1";
const TRANSACTION: &[u8; 4] = b"VDW1";
const HEADER: usize = 12; // Kind, little-endian protected length and its complement.
const MAX_PROTECTED: usize = MAX_MANIFEST + OVERHEAD;
pub(super) const MAX_HEAD: usize = 2 * (HEADER + MAX_PROTECTED);
pub(super) const INTERVAL: usize = 16;
const MAX_LIVE: u64 = MAX_HISTORY + MAX_TOTAL + 2 * MAX_SOURCE;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
enum Record<T> {
    Snapshot {
        scope: String,
        nonce: [u8; 16],
        state: Option<T>,
    },
    Transaction {
        previous: [u8; 32],
        state: T,
    },
}

pub(super) enum Write {
    Snapshot,
    Transaction,
}

pub(super) struct Update<'a> {
    pub(super) bytes: Vec<u8>,
    pub(super) retired: Vec<&'a str>,
}

#[derive(Default)]
pub(super) struct Journal {
    pub(super) latest: Option<Manifest>,
    pub(super) ids: BTreeSet<String>,
    live: u64,
    transactions: usize,
    // Only a fully verified, untorn journal can be extended in place.
    last: Option<[u8; 32]>,
}

fn encode(record: Record<&Manifest>) -> Outcome<Vec<u8>> {
    let kind = match record {
        Record::Snapshot { .. } => SNAPSHOT,
        Record::Transaction { .. } => TRANSACTION,
    };
    let mut plain = serde_json::to_vec(&record).map_err(|_| unavailable())?;
    if plain.len() > MAX_MANIFEST {
        return Err(limit());
    }
    let protected = platform::protect(&mut plain, true)?;
    if protected.is_empty() || protected.len() > MAX_PROTECTED {
        return Err(limit());
    }
    let len = protected.len() as u32;
    let mut bytes = Vec::with_capacity(HEADER + protected.len());
    bytes.extend_from_slice(kind);
    bytes.extend_from_slice(&len.to_le_bytes());
    bytes.extend_from_slice(&(!len).to_le_bytes());
    bytes.extend_from_slice(&protected);
    Ok(bytes)
}

fn decode<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Outcome<T> {
    if bytes.len() > MAX_PROTECTED {
        return Err(unavailable());
    }
    let plain = platform::protect(&mut bytes.to_vec(), false)?;
    if plain.len() > MAX_MANIFEST {
        return Err(unavailable());
    }
    serde_json::from_slice(&plain).map_err(|_| unavailable())
}

// Only a prefix of the expected frame can be a torn tail. A damaged length
// must not turn a complete but corrupt transaction into a shorter journal.
fn frame<'a>(bytes: &'a [u8], kind: &[u8; 4]) -> Outcome<Option<&'a [u8]>> {
    let prefix = bytes.len().min(kind.len());
    if bytes[..prefix] != kind[..prefix] {
        return Err(unavailable());
    }
    if bytes.len() < 8 {
        return Ok(None);
    }
    let len = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
    let check = bytes.len().min(HEADER) - 8;
    if len == 0
        || len as usize > MAX_PROTECTED
        || bytes[8..8 + check] != (!len).to_le_bytes()[..check]
    {
        return Err(unavailable());
    }
    Ok(bytes.get(..HEADER + len as usize))
}

impl Journal {
    fn accept(&mut self, scope: &str, state: Manifest) -> Outcome<()> {
        state.validate(scope)?;
        for blob in state.blobs() {
            let mut remaining = blob.bytes;
            for id in &blob.parts {
                let size = remaining.min(PART as u64);
                if self.ids.insert(id.clone()) {
                    self.live += size;
                }
                remaining -= size;
            }
        }
        self.latest = Some(state);
        Ok(())
    }

    pub(super) fn read(scope: &str, original: Option<&[u8]>) -> Outcome<Self> {
        let mut journal = Self::default();
        let Some(mut bytes) = original else {
            return Ok(journal);
        };
        if bytes.len() > MAX_HEAD {
            return Err(unavailable());
        }
        if !bytes.starts_with(SNAPSHOT) {
            // An existing protected, single-manifest draft upgrades on write.
            journal.accept(scope, decode(bytes)?)?;
            return Ok(journal);
        }
        let snapshot = frame(bytes, SNAPSHOT)?.ok_or_else(unavailable)?;
        let Record::Snapshot {
            scope: owner,
            state,
            ..
        } = decode::<Record<Manifest>>(&snapshot[HEADER..])?
        else {
            return Err(unavailable());
        };
        if owner != scope {
            return Err(unavailable());
        }
        if let Some(state) = state {
            journal.accept(scope, state)?;
        }
        let mut previous: [u8; 32] = Sha256::digest(snapshot).into();
        bytes = &bytes[snapshot.len()..];
        while !bytes.is_empty() {
            if journal.transactions >= INTERVAL {
                return Err(unavailable());
            }
            let Some(transaction) = frame(bytes, TRANSACTION)? else {
                // Start a new generation on the next write. The original
                // bytes, including this tail, still participate in the CAS.
                return Ok(journal);
            };
            let Record::Transaction {
                previous: parent,
                state,
            } = decode::<Record<Manifest>>(&transaction[HEADER..])?
            else {
                return Err(unavailable());
            };
            if parent != previous {
                return Err(unavailable());
            }
            journal.accept(scope, state)?;
            journal.transactions += 1;
            previous = Sha256::digest(transaction).into();
            bytes = &bytes[transaction.len()..];
        }
        journal.last = Some(previous);
        Ok(journal)
    }

    pub(super) fn prepare(
        &self,
        original: Option<&[u8]>,
        next: &Manifest,
        action: Write,
    ) -> Outcome<Update<'_>> {
        let snapshot = |state| {
            encode(Record::Snapshot {
                scope: next.scope.clone(),
                nonce: rand::random(),
                state,
            })
        };
        let transaction = |previous| {
            encode(Record::Transaction {
                previous,
                state: next,
            })
        };
        if matches!(action, Write::Snapshot) {
            return Ok(Update {
                bytes: snapshot(Some(next))?,
                retired: self.ids.iter().map(String::as_str).collect(),
            });
        }
        if let (Some(original), Some(previous)) = (original, self.last)
            && self.transactions < INTERVAL
            && self.live <= MAX_LIVE
        {
            let suffix = transaction(previous)?;
            if original.len() + suffix.len() <= MAX_HEAD {
                return Ok(Update {
                    bytes: [original, &suffix].concat(),
                    retired: Vec::new(),
                });
            }
        }
        // Checkpoint the previous complete state, leaving the incoming
        // transaction recoverable independently even at a rotation boundary.
        let mut bytes = snapshot(self.latest.as_ref())?;
        let suffix = transaction(Sha256::digest(&bytes).into())?;
        bytes.extend_from_slice(&suffix);
        let keep: BTreeSet<_> = self
            .latest
            .iter()
            .flat_map(Manifest::blobs)
            .flat_map(|blob| &blob.parts)
            .collect();
        let retired = self
            .ids
            .iter()
            .filter(|id| !keep.contains(*id))
            .map(String::as_str)
            .collect();
        Ok(Update { bytes, retired })
    }
}
