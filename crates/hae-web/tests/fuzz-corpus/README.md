# Fuzz corpus

Inputs that once made extraction panic, kept so `tests/extract.rs::fuzz_light` replays them on every run
(`*.bin`, raw bytes; each is fed as HTML, XML, RSS and markdown). Never delete one: fix the code instead.
