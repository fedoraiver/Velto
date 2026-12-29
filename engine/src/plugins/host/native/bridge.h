#pragma once
#include <stddef.h>
#include <stdint.h>

// Version 6. Every pointer is borrowed for one call in the worker process.
// The main thread owns instances and UI. Only process runs on the DSP thread.
constexpr int32_t kMaxAudioInputs = 4;
constexpr int32_t kMaxAudioOutputs = 16;
static_assert(kMaxAudioInputs <= kMaxAudioOutputs && kMaxAudioOutputs < 32);

struct Note {
    double quarter;
    uint32_t offset;
    int32_t id;
    uint8_t key, velocity, channel, on;
};
struct Context {
    int64_t project;
    double tempo, quarter, bar;
    uint32_t numerator, denominator, playing;
    int32_t bar_number;
};
struct Change {
    uint32_t id;
    uint16_t offset, stage;
    double value;
};
struct Block {
    int64_t continuous;
    double cycle_start, cycle_end;
    uint32_t cycling, frames, count, points;
    Context contexts[16];
    Change changes[256];
    Note notes[256];
    float samples[128][2];
    float aux[kMaxAudioOutputs - 1][128][2];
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
    uint32_t latency, tail, instrument, open, focused, text, count;
    Key keys[32];
    uint32_t audio_inputs, audio_outputs;
};
struct Parameter {
    double value;
    uint32_t id, steps, automatable;
    uint16_t title[128];
};
struct State {
    const uint8_t* data;
    uint32_t size;
};
using StateSink = int32_t (*)(void*, State, State);
struct Api {
    uint32_t version, size, block_size, status_size;
    int32_t (*create)(const char*, const char*, uint32_t, uint32_t, uint32_t, uint32_t, uint32_t, State, State, void**);
    int32_t (*parameter)(void*, int32_t, Parameter*);
    int32_t (*inspect)(void*, Status*);
    int32_t (*editor)(void*, uint32_t);
    // A null block ends processing on the processing thread before release.
    int32_t (*process)(void*, Block*);
    void (*release)(void*);
    void (*pump)();
    // Mode 0 probes a verified state (1 means a gesture is in flight),
    // 1 takes a completed edit and 2 checks the live preimage.
    int32_t (*capture)(void*, uint32_t, void*, StateSink);
    int32_t (*restore)(void*, State, State);
    void (*bindings)(void*, uint64_t, const Shortcut*, uint32_t);
};
static_assert(sizeof(Context)==48 && offsetof(Context, bar_number)==44 && sizeof(Change)==16);
static_assert(sizeof(Block)==27432 && offsetof(Block, samples)==11048 && offsetof(Block, aux)==12072);
static_assert(sizeof(Note)==24 && sizeof(Status)==420 &&
              sizeof(Parameter)==280 && sizeof(Api)==96 && sizeof(Shortcut)==32);
