#pragma once
#include <stdint.h>

// Version 2. Every pointer is borrowed for one call in the worker process.
// The main thread owns instances and UI. Only process runs on the DSP thread.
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
};
struct Key {
    uint32_t vk, scan, flags;
};
struct Status {
    uint32_t latency, tail, instrument, open, focused, text, count;
    Key keys[32];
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
struct Api {
    uint32_t version, size, block_size, status_size;
    int32_t (*create)(const char*, const char*, uint32_t, uint32_t, uint32_t, State, State, void**);
    int32_t (*parameter)(void*, int32_t, Parameter*);
    int32_t (*inspect)(void*, Status*);
    int32_t (*editor)(void*, uint32_t);
    // A null block ends processing on the processing thread before release.
    int32_t (*process)(void*, Block*);
    void (*release)(void*);
    void (*pump)();
};
static_assert(sizeof(Note)==24 && sizeof(Block)==12072 && sizeof(Status)==412 &&
              sizeof(Parameter)==280 && sizeof(Api)==72);
