//! CoreMIDI can retain offline endpoints. Only expose current, unambiguous
//! native identities to the shared approval, routing and disconnect logic.
use super::Direction;
use std::collections::HashSet;

#[cfg(target_os = "macos")]
pub(super) fn online(direction: Direction, uid: i32) -> bool {
    use coremidi_sys::{
        MIDIObjectFindByUniqueID, MIDIObjectGetIntegerProperty, kMIDIObjectType_Destination,
        kMIDIObjectType_Source, kMIDIPropertyOffline, kMIDIUnknownProperty,
    };
    let expected = match direction {
        Direction::Input => kMIDIObjectType_Source,
        Direction::Output => kMIDIObjectType_Destination,
    };
    let mut object = 0;
    let mut kind = 0;
    // SAFETY: Both output pointers refer to live, correctly typed scalars.
    // CoreMIDI owns the returned object and can remove it between calls.
    let status = unsafe { MIDIObjectFindByUniqueID(uid, &mut object, &mut kind) };
    if status != 0 || object == 0 || kind != expected {
        return false;
    }
    let mut offline = 0;
    // SAFETY: The property is an integer and the destination lives through
    // the call. A virtual endpoint may omit this optional property.
    let status =
        unsafe { MIDIObjectGetIntegerProperty(object, kMIDIPropertyOffline, &mut offline) };
    status == kMIDIUnknownProperty || (status == 0 && offline == 0)
}

pub(super) fn available<P>(
    candidates: impl Iterator<Item = (P, String, Option<String>)>,
    direction: Direction,
    online: impl Fn(Direction, i32) -> bool,
) -> impl Iterator<Item = (P, String, String)> {
    let mut seen = HashSet::new();
    let mut ambiguous = HashSet::new();
    let candidates: Vec<_> = candidates
        .filter_map(|(port, address, name)| {
            // midir 0.11.2 prints the unsigned bit pattern of the signed
            // MIDIUniqueID and substitutes zero when the property is missing.
            let uid = address.parse::<u32>().ok()? as i32;
            if uid == 0 {
                return None;
            }
            if !seen.insert(uid) {
                ambiguous.insert(uid);
            }
            Some((uid, port, address, name))
        })
        .collect();
    candidates
        .into_iter()
        .filter_map(move |(uid, port, address, name)| {
            let name = name?;
            (!ambiguous.contains(&uid) && !name.trim().is_empty() && online(direction, uid))
                .then_some((port, address, name))
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::midi_ports::backend::endpoint;

    #[test]
    fn coremidi_requires_unique_live_native_ids_in_the_requested_direction() {
        let ports = [
            ("0", "Keys"),
            ("missing", "Keys"),
            ("1", "Keys"),
            ("1", "Renamed"),
            ("2", "Offline"),
            ("3", "Keys"),
            ("4294967295", "Keys"),
            ("4", " "),
        ];
        let enumerate = |direction| {
            available(
                ports
                    .iter()
                    .enumerate()
                    .map(|(i, &(uid, name))| (i, uid.into(), Some(name.into()))),
                direction,
                |direction, uid| {
                    matches!(
                        (direction, uid),
                        (Direction::Input, 1 | -1 | 3) | (Direction::Output, 4)
                    )
                },
            )
            .map(|(i, uid, name)| (i, endpoint(direction, uid, name)))
            .collect::<Vec<_>>()
        };
        let inputs = enumerate(Direction::Input);
        assert_eq!(inputs.len(), 2);
        assert_eq!((inputs[0].0, inputs[1].0), (5, 6));
        assert_ne!(inputs[0].1.id, inputs[1].1.id);
        assert_eq!(
            inputs[1].1,
            endpoint(Direction::Input, "4294967295".into(), "Keys".into())
        );
        assert!(enumerate(Direction::Output).is_empty());
    }

    #[test]
    fn coremidi_unreadable_name_still_makes_the_uid_ambiguous() {
        for direction in [Direction::Input, Direction::Output] {
            for names in [[None, Some("Keys")], [Some("Keys"), None]] {
                let ports = names
                    .into_iter()
                    .enumerate()
                    .map(|(i, name)| (i, "37".into(), name.map(String::from)));
                assert!(
                    available(ports, direction, |_, _| panic!("ambiguous endpoint"))
                        .next()
                        .is_none()
                );
            }
        }
    }

    #[test]
    fn coremidi_reconnect_does_not_redirect_an_approved_output_by_name() {
        let approved = endpoint(Direction::Output, "41".into(), "IAC".into());
        let lookup = |online_uid: i32, name: &str| {
            let ports = [
                (1, "42".into(), Some("IAC".into())),
                (2, "41".into(), Some(name.into())),
            ];
            available(ports.into_iter(), Direction::Output, |_, uid| {
                uid == online_uid
            })
            .find_map(|(p, uid, name)| {
                (endpoint(Direction::Output, uid, name).id == approved.id).then_some(p)
            })
        };
        assert_eq!(lookup(42, "IAC"), None);
        assert_eq!(lookup(41, "Renamed"), None);
        assert_eq!(lookup(41, "IAC"), Some(2));
    }
}
