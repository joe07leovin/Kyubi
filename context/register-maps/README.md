# Register maps (device-profile packs)

Each file is one device's Modbus map as data (crates/kyubi-register-map): who made it, how a
device is recognised (Modbus device identification, or a model register), and each point's
address, name, unit, scale, offset, meanings and physical quantity. `physics.toml` holds the
checks a proposed map must pass against observed values.

The shipped packs are EXAMPLE devices written for Kyubi (Apache-2.0 OR MIT, like this
repository's own data); they are not any real maker's map. A real maker's published map is
added as its own pack with its source and licence recorded in `[pack]`.
