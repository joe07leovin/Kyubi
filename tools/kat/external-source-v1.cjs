// Independent adapter-text identity vectors (development format).
const { createHash } = require("node:crypto");
const sha = bytes => createHash("sha256").update(bytes).digest("hex");
const lp = value => {
  const bytes = Buffer.from(value);
  const length = Buffer.alloc(8);
  length.writeBigUInt64BE(BigInt(bytes.length));
  return Buffer.concat([length, bytes]);
};
const protocol = "vendor.io";
const address = "axis:temp/é";
console.log("external_channel", sha(Buffer.concat([
  lp("selvedge.channel.v1"), lp("device-1"), lp(protocol), lp(address),
])));
console.log("installed_origin", sha(Buffer.concat([
  Buffer.from("kyubi/installed-source-origin/v1\0"), lp(protocol),
  lp("bridge://site-a/machine-1"), Buffer.alloc(32,0x11), Buffer.alloc(32,0x22),
])));
