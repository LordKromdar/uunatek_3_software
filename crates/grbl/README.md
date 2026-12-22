# plotte-rs-grbl

GRBL 1.1 serial connection actor for the
[plotte.rs](https://github.com/berkes/plotte.rs) pen-plotter controller.

Handles streaming with character-counting flow control, realtime
commands (hold/resume/status/soft-reset), status parsing, and abort
recovery. See the [full documentation](https://github.com/berkes/plotte.rs)
for details.
