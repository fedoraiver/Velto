#pragma once
#include <stdint.h>

// Version 2.1. Every pointer is borrowed for one call in the worker process.
// The main thread owns instances and UI. Only process runs on the DSP thread.
struct Note {
    uint32_t offset;
    int32_t id;
    uint8_t key, velocity, channel, on;
};
struct Block {
    int64_t project, continuous;
    double tempo, quarter, bar, cycle_start, cycle_end;
    uint32_t numerator, denominator, playing, cycling;
    uint32_t frames, count;
    Note notes[256];
    float samples[128][2];
};
struct Shortcut {
    uint32_t steps[8];
};
// Preserve the status capacity and 12-byte slot layout. Only a completed
// whitelist match can occupy a slot. No keyboard event crosses this ABI.
struct Key {
    uint32_t epoch_low, epoch_high, index;
};
struct Status {
    uint32_t latency, instrument, open, focused, text, count;
    Key keys[32];
};
struct State {
    const uint8_t* data;
    uint32_t size;
};
struct Api {
    uint32_t version, size, block_size, status_size;
    int32_t (*create)(const char*, const char*, uint32_t, State, State, void**);
    int32_t (*inspect)(void*, Status*);
    int32_t (*editor)(void*, uint32_t);
    // A null block ends processing on the processing thread before release.
    int32_t (*process)(void*, Block*);
    void (*release)(void*);
    void (*pump)();
    void (*bindings)(void*, uint64_t, const Shortcut*, uint32_t);
};
static_assert(sizeof(Note)==12 && sizeof(Block)==4176 && sizeof(Status)==408 && sizeof(Api)==72 && sizeof(Shortcut)==32);
