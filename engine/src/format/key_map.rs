use super::{Parsed, Reader};
use crate::model::key_map::{Key, KeyMap};

pub(super) fn read(r: &mut Reader, map: &mut KeyMap) -> Parsed<()> {
    let midi = r.number("Key MIDI number", 0, 127)?;
    if map.get(midi).is_some() {
        return Err(format!("Duplicate key mapping for MIDI {midi}."));
    }
    let mut key = Key {
        midi,
        ..Default::default()
    };
    while r.more() {
        match r.word("key option")? {
            "name" if key.name.is_none() => key.name = Some(r.text()?),
            "comment" if key.comment.is_none() => key.comment = Some(r.text()?),
            "color" if key.color.is_none() => key.color = Some(r.rgb("key")?),
            "keyswitch" if !key.keyswitch => key.keyswitch = true,
            field => return Err(format!("Duplicate or unknown key option '{field}'.")),
        }
    }
    key.validate()?;
    map.keys.push(key);
    Ok(())
}
