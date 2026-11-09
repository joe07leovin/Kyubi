// Independent JS encoding of ADR0037. Existing vector files are never rewritten.
const { createHash } = require("node:crypto");
const sha = bytes => createHash("sha256").update(bytes).digest("hex");
const lp = value => {
  const bytes = Buffer.from(value);
  const length = Buffer.alloc(8);
  length.writeBigUInt64BE(BigInt(bytes.length));
  return Buffer.concat([length, bytes]);
};
const protocol = "vendor.io";
const address = `v1:${Buffer.byteLength(protocol)}:${protocol}axis:temp/é`;
console.log("external_channel", sha(Buffer.concat([
  lp("selvedge.channel.v1"), lp("device-1"), Buffer.from([4]), lp(address),
])));
console.log("installed_origin", sha(Buffer.concat([
  Buffer.from("kyubi/installed-source-origin/v1\0"), Buffer.from([4]),
  lp("bridge://site-a/machine-1"), Buffer.alloc(32,0x11), Buffer.alloc(32,0x22),
])));
