package io.kyubi.plc4x;

import java.math.BigDecimal;
import java.math.BigInteger;
import java.nio.ByteBuffer;

/** Exact source-v3 scalar representations. Widths are format constants, not tuning. */
final class Values {
    private Values() {}

    static byte[] encode(String encoding, Object value) {
        if (encoding.equals("bool")) {
            if (!(value instanceof Boolean b)) throw new IllegalArgumentException("type");
            return new byte[] {(byte) (b ? 1 : 0)};
        }
        if (encoding.equals("f32be")) {
            if (!(value instanceof Float f)) throw new IllegalArgumentException("type");
            return ByteBuffer.allocate(Float.BYTES).putInt(Float.floatToRawIntBits(f)).array();
        }
        if (encoding.equals("f64be")) {
            if (!(value instanceof Double d)) throw new IllegalArgumentException("type");
            return ByteBuffer.allocate(Double.BYTES).putLong(Double.doubleToRawLongBits(d)).array();
        }
        int width = switch (encoding) {
            case "i8", "u8" -> Byte.BYTES;
            case "i16be", "u16be" -> Short.BYTES;
            case "i32be", "u32be" -> Integer.BYTES;
            case "i64be", "u64be" -> Long.BYTES;
            default -> throw new IllegalArgumentException("unsupported encoding");
        };
        if (!(value instanceof Number) || value instanceof Float || value instanceof Double) {
            throw new IllegalArgumentException("type");
        }
        BigInteger integer = value instanceof BigInteger b ? b
            : value instanceof BigDecimal b ? b.toBigIntegerExact()
            : BigInteger.valueOf(((Number) value).longValue());
        int bits = width * Byte.SIZE;
        boolean unsigned = encoding.startsWith("u");
        if (unsigned ? integer.signum() < 0 || integer.bitLength() > bits
                     : integer.bitLength() >= bits) {
            throw new IllegalArgumentException("range");
        }
        var bytes = ByteBuffer.allocate(width);
        switch (width) {
            case Byte.BYTES -> bytes.put(integer.byteValue());
            case Short.BYTES -> bytes.putShort(integer.shortValue());
            case Integer.BYTES -> bytes.putInt(integer.intValue());
            case Long.BYTES -> bytes.putLong(integer.longValue());
            default -> throw new IllegalArgumentException("width");
        }
        return bytes.array();
    }
}
