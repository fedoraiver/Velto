# Returning a touched fader to its starting point could save an intermediate gain

English | [中文](128fab5a-96b0-4e24-8c14-d4c7a4b3e4b2-console-touch-return.zh.md)

## Trigger and cause

Touch a fader just after the motor reports a position, move it away and return before release. The previous 100 ms echo filter compared the return packet with recent motor feedback. It dropped the matching position and left the intermediate preview ready to commit.

## Fix and checks

[The surface](../../engine/src/session/midi_ports/console/surface.rs) ignores motor movement until the user touches the fader. It pauses motor feedback while the user holds the fader. During the gesture it accepts the starting position and clears the preview. Only lamp-on packets use the echo history. Releasing a button always clears its latch.

[The regression](../../engine/src/session/midi_ports/console/tests.rs) `console_touch_returning_to_the_motor_position_is_a_no_op` feeds the exact motor packet back after a simulated drag. It requires an empty preview and no gain command on release. The simulated gesture passed. Static inspection confirms that the console requires a touch for all fader input. Delayed echoes on physical hardware remain unverified. See [console setup](../midi-ports.md).
