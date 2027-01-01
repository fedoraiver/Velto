#pragma once
#include <stddef.h>
#include <stdint.h>

#ifdef _WIN32
#define VELTO_EXPORT __declspec(dllexport)
#else
#define VELTO_EXPORT __attribute__((visibility("default")))
#endif

// Version 9. Every pointer is borrowed for one call in the worker process.
// The main thread owns instances and UI. Only ready and process run on the
// processing thread. The worker serializes both against all status queries.
struct Note {
    enum : uint8_t { Off = 0, On = 1, Expression = 2 };
    enum : uint8_t { Bend = 1, Pressure = 2, Slide = 4, Fixed = 8, Axes = 7 };
    double quarter;
    uint16_t offset;
    uint8_t slot, flags;
    int32_t id;
    uint8_t key, velocity, channel, kind;
    int16_t bend;
    uint8_t pressure, slide;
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
};
using AuxBuffer = float[128][2];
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
    uint32_t flags, processing;
};
// Keep in sync with native/status.rs. A poll never consumes editor keys.
enum class Query : uint32_t { Poll, View, Refresh, Recheck, Negotiate, Reject };
enum Fault : int32_t {
    Healthy, WrongThread, InvalidGesture, InvalidValue, QueueOverflow, Exception,
    ProcessingFailed, ProcessingException, IoChanged, RoutingChanged, RecheckFailed,
    InvalidStatus, ParameterMetadata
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
    // Each list contains strictly increasing positive auxiliary bus indices.
    // Bus zero is implicit. A null pointer is valid only for an empty list.
    int32_t (*create)(const char*, const char*, uint32_t, uint32_t, uint32_t,
                      const uint32_t* input_ids, uint32_t input_count,
                      const uint32_t* output_ids, uint32_t output_count, State, State, void**);
    int32_t (*parameter)(void*, int32_t, Parameter*);
    int32_t (*inspect)(void*, Query, Status*);
    int32_t (*editor)(void*, uint32_t);
    // Count is max(input_count, output_count). Read all compact inputs before
    // returning compact outputs in their own order. Stop with null, null, 0.
    int32_t (*process)(void*, Block*, AuxBuffer* aux, uint32_t count);
    void (*release)(void*);
    void (*pump)();
    // Mode 0 probes a verified state (1 means a gesture is in flight),
    // 1 takes a completed edit and 2 checks the live preimage.
    int32_t (*capture)(void*, uint32_t, void*, StateSink);
    int32_t (*restore)(void*, State, State);
    void (*bindings)(void*, uint64_t, const Shortcut*, uint32_t);
    // Return zero only when the caller can consume a packet.
    int32_t (*ready)(void*);
};
static_assert(sizeof(Context)==48 && offsetof(Context, bar_number)==44 && sizeof(Change)==16);
static_assert(sizeof(Block)==12072 && alignof(Block)==8 && offsetof(Block, notes)==4904 &&
              offsetof(Block, samples)==11048 && sizeof(AuxBuffer)==1024);
static_assert(sizeof(Note)==24 && alignof(Note)==8 && offsetof(Note, quarter)==0 &&
              offsetof(Note, offset)==8 && offsetof(Note, slot)==10 && offsetof(Note, flags)==11 &&
              offsetof(Note, id)==12 && offsetof(Note, key)==16 && offsetof(Note, velocity)==17 &&
              offsetof(Note, channel)==18 && offsetof(Note, kind)==19 && offsetof(Note, bend)==20 &&
              offsetof(Note, pressure)==22 && offsetof(Note, slide)==23);
static_assert(offsetof(Api, create)==16);
static_assert(sizeof(Status)==428 && offsetof(Status, flags)==420 &&
              sizeof(Parameter)==280 && sizeof(Api)==104 && sizeof(Shortcut)==32);
