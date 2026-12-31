# Shakes of real cameras

`shakes.bin` holds the movements of cameras in real hands, cars and helicopters, recorded by Ian Hubert and Nathan Vegdahl for Camera
Shakify (https://github.com/EatTheFuture/camera_shakify, commit a59d9f91dd899dd5e8539dec1e7d5d2c69516920). They gave the recordings to the
public domain under CC0-1.0. The add-on's code is not used here.

24 rows a second, each of six 32-bit numbers, low byte first: meters along the camera's x, y and z, then radians about them. Each recording is
centered on zero and ends where it begins. They stand one after the other by name; `crates/nodes/src/camera/rigs.rs` says how long each is.
