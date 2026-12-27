"""Vary only the selected note velocities in a single undoable edit."""

from random import Random


def run(ctx, amount=6, seed=0):
    """Apply a reproducible, nonzero velocity change to each selected note."""
    if type(amount) is not int or not 1 <= amount <= 126:
        raise ValueError("amount must be an integer from 1 to 126")
    if type(seed) is not int:
        raise ValueError("seed must be an integer")
    notes = ctx.selection.notes
    if not notes:
        raise ValueError("Select one or more notes in the piano roll first.")

    rng = Random(seed)
    with ctx.transaction("Humanize velocities") as tx:
        for note in notes:
            low = max(1, note.velocity - amount)
            high = min(127, note.velocity + amount)
            # Skip the original value without bias or retrying at the boundaries.
            value = rng.randrange(low, high)
            if value >= note.velocity:
                value += 1
            tx.update_note(note, velocity=value)
    ctx.log(f"Updated velocity for {len(notes)} selected note{'s' if len(notes) != 1 else ''}.")
    return {"changed": len(notes), "amount": amount, "seed": seed}
