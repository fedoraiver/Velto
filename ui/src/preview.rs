//! A pointer release ends capture. The displayed value lives until the
//! corresponding document, transport sync or parameter readback takes over.
use crate::remote::Event;
use egui::{Context, Id};
use serde_json::Value;
use std::{any::Any, sync::Arc, time::Instant};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Until {
    Document(u64),
    Status,
    Readback,
}

#[derive(Clone)]
struct Display {
    key: Id,
    until: Until,
    value: Arc<dyn Any + Send + Sync>,
}

#[derive(Clone)]
struct Pending {
    ticket: u64,
    display: Display,
    accepted: Option<Instant>,
}

#[derive(Clone, Default)]
struct Previews {
    pass: u64,
    staged: Vec<(Value, Display)>,
    sent: Vec<Pending>,
    next: u64,
    session: Option<Id>,
    project: Option<Id>,
}

fn with<R>(ctx: &Context, f: impl FnOnce(&mut Previews) -> R) -> R {
    ctx.data_mut(|data| f(data.get_temp_mut_or_default::<Previews>(Id::NULL)))
}

// Keep the actual outgoing JSON only until the desktop has arbitrated all
// panels, shortcuts and dialogs. Never add presentation data to a command.
pub(crate) fn stage<T: Clone + Send + Sync + 'static>(
    ctx: &Context,
    key: Id,
    request: &Value,
    until: Until,
    value: T,
) {
    let pass = ctx.cumulative_pass_nr();
    with(ctx, |p| {
        if p.pass != pass {
            p.staged.clear();
            p.pass = pass;
        }
        p.staged.retain(|(_, d)| d.key != key);
        p.staged.push((
            request.clone(),
            Display {
                key,
                until,
                value: Arc::new(value),
            },
        ));
    });
}

pub(crate) fn get<T: Clone + Send + Sync + 'static>(ctx: &Context, key: Id) -> Option<T> {
    let pass = ctx.cumulative_pass_nr();
    let value = with(ctx, |p| {
        let staged = p
            .staged
            .iter()
            .rev()
            .map(|(_, d)| d)
            .filter(|_| p.pass == pass);
        let sent = p.sent.iter().rev().map(|s| &s.display);
        staged
            .chain(sent)
            .find(|d| d.key == key)
            .map(|d| d.value.clone())
    })?;
    value.downcast_ref::<T>().cloned()
}

pub(crate) fn clear(ctx: &Context, key: Id) {
    with(ctx, |p| {
        p.staged.retain(|(_, d)| d.key != key);
        p.sent.retain(|s| s.display.key != key);
    });
}

pub(crate) fn dispatch(ctx: &Context, outgoing: Option<&Value>) -> Option<u64> {
    with(ctx, |p| {
        let mut ticket = None;
        for (request, display) in p.staged.drain(..) {
            if Some(&request) != outgoing {
                continue;
            }
            let id = *ticket.get_or_insert_with(|| {
                p.next += 1;
                p.next
            });
            // A newer gesture at the same address supersedes that view only.
            p.sent.retain(|s| s.display.key != display.key);
            p.sent.push(Pending {
                ticket: id,
                display,
                accepted: None,
            });
        }
        ticket
    })
}

pub(crate) fn reply(ctx: &Context, ticket: u64, reply: &Value) {
    let now = Instant::now();
    with(ctx, |p| {
        p.sent.retain_mut(|s| {
            if s.ticket != ticket || s.accepted.is_some() {
                return true;
            }
            if reply["ok"] != true {
                return false;
            }
            // A transport edit changes status without changing the project.
            if s.display.until != Until::Status && reply["result"]["changed"] == false {
                return false;
            }
            if let Until::Document(base) = s.display.until
                && reply["result"]["revision"]
                    .as_u64()
                    .is_some_and(|revision| revision <= base)
            {
                return false;
            }
            s.accepted = Some(now);
            true
        })
    });
}

pub(crate) fn acknowledged(ctx: &Context, key: Id) -> Option<Instant> {
    with(ctx, |p| {
        p.sent.iter().rev().find(|s| s.display.key == key)?.accepted
    })
}

pub(crate) fn document(ctx: &Context, revision: u64) {
    with(ctx, |p| {
        p.sent
            .retain(|s| !matches!(s.display.until, Until::Document(base) if revision > base))
    });
}

pub(crate) fn status(ctx: &Context) {
    // Remote serializes exchange, reply, then a fresh sync on the same socket.
    // A sync queued before this command's reply must not consume its value.
    with(ctx, |p| {
        p.sent
            .retain(|s| s.display.until != Until::Status || s.accepted.is_none())
    });
}

pub(crate) fn offline(ctx: &Context) {
    with(ctx, |p| {
        p.sent.clear();
        p.staged.clear();
        p.session = None;
        p.project = None;
    });
}

pub(crate) fn observe(ctx: &Context, event: &Event) {
    match event {
        Event::Offline(_) => offline(ctx),
        Event::ProjectSession(id, package) => {
            let draft = &package["draft"];
            let identity = Id::new((
                id,
                package["path"].as_str(),
                draft["workspace"].as_str(),
                draft["actor_id"].as_str(),
            ));
            with(ctx, |p| {
                if p.session
                    .replace(identity)
                    .is_some_and(|old| old != identity)
                {
                    p.sent.clear();
                    p.staged.clear();
                }
            });
        }
        Event::Snapshot(_, doc, ..) => {
            status(ctx);
            if let Some(doc) = doc {
                let identity = Id::new((&doc.file, doc.project.as_ref().map(|p| &p.id)));
                with(ctx, |p| {
                    if p.project
                        .replace(identity)
                        .is_some_and(|old| old != identity)
                        || doc.error.is_some()
                        || doc.project.is_none()
                    {
                        p.sent.clear();
                        p.staged.clear();
                    }
                });
                document(ctx, doc.revision);
            }
        }
        Event::Response(_, response, _, Some(ticket)) => {
            if let Some(id) = ticket.preview {
                reply(ctx, id, response);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests;
