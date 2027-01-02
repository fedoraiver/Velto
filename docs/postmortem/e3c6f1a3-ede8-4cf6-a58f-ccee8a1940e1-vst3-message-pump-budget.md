# Consecutive Windows messages delayed VST3 control replies

English | [中文](e3c6f1a3-ede8-4cf6-a58f-ccee8a1940e1-vst3-message-pump-budget.zh.md)

## Trigger and evidence

After the [startup verifier lifetime fix](a8d82528-6796-4412-b78b-889e1c79e286-vst3-verifier-lifetime.md), Analog Lab V could still report `Plugin control timeout or invalid response` after loading without an editor. The [worker](../../engine/src/plugins/host/ipc.rs) pumps Windows messages on its control thread before taking the next pipe request. In this case the engine found no queued reply at the two-second deadline. The error alone does not establish whether the worker crashed.

In trace `repeat1Z`, pump turn 77 began 515 ms after the first pump. Dispatch 27 took about 1,344 ms. Dispatch 28 then ran for at least 781 ms in the same turn. No service call intervened. The [message loop](../../engine/src/plugins/host/native/editor.cpp) limited each turn to 256 messages, but just two callbacks kept the control thread busy for more than two seconds.

## Yield before removing the next message

The Windows bridge starts a four-millisecond budget using `std::chrono::steady_clock` on each turn. With no pending gesture it can always try the first message. From then on it checks elapsed time before each `PeekMessageW` with `PM_REMOVE`, including after consuming a shortcut. Once the budget expires, the worker can service the control pipe. The next message stays in the Windows queue in its original position. The gesture pause, shortcut rules, message count limit and control deadline are unchanged.

## Verification and limits

All four existing Windows x64 Release CMake checks exited with code 0 against a production bridge containing `6c9c59c7`. After adding `cf5937e9`, all five checks exited with code 0, including the new [CMake target](../../engine/src/plugins/host/native/CMakeLists.txt) `velto_editor_pump_test`.

The [Windows regression](../../engine/src/plugins/host/native/editor_pump_test.cpp) posts messages to a message-only window and calls the production bridge's `Api::pump`. The first two callbacks each sleep for 12 ms. Each must get its own turn with the next message still queued. The remaining 257 messages must arrive exactly once in order, with at most 256 per turn. A busy machine may dispatch fewer.

On Windows with Rust host `edb42715` and bridge `6c9c59c7`, all five Analog Lab V VST3 runs (`normal1Z` through `normal5Z`) loaded without opening an editor. Each run had a distinct `generation` and passed its final check between 10.06 and 10.11 seconds. All five stops and removals succeeded. These runs cover only the observed machine load.

The budget cannot interrupt a single callback. In `repeat3Z` and `repeat4Z`, a single dispatch was still running after 2,047 ms and 2,000 ms respectively. These cases can still exceed the control deadline. For delays while creating a view, see [A slow native editor takes down a healthy plug-in host](5d57643b-0145-4279-8e64-e39b873bccb8-slow-plugin-editor.md).
