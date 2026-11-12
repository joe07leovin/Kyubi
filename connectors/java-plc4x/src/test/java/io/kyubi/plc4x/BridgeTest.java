package io.kyubi.plc4x;

import static org.junit.jupiter.api.Assertions.*;
import java.io.ByteArrayInputStream;
import java.io.ByteArrayOutputStream;
import java.math.BigInteger;
import java.nio.charset.StandardCharsets;
import org.junit.jupiter.api.Test;

class BridgeTest {
    private Frames frames() { return new Frames(65536, 65536, 32); }
    private ByteArrayInputStream input(String text) {
        return new ByteArrayInputStream(text.getBytes(StandardCharsets.UTF_8));
    }

    @Test void scalarBytesPreserveSignedUnsignedAndFloatBits() {
        assertArrayEquals(new byte[] {(byte) 0x80, 0}, Values.encode("i16be", -32768));
        assertArrayEquals(new byte[] {(byte) 0xff, (byte) 0xff}, Values.encode("u16be", 65535));
        assertArrayEquals(new byte[] {(byte) 0xff, (byte) 0xff, (byte) 0xff, (byte) 0xff,
            (byte) 0xff, (byte) 0xff, (byte) 0xff, (byte) 0xff},
            Values.encode("u64be", new BigInteger("18446744073709551615")));
        assertArrayEquals(new byte[] {(byte) 0x80, 0, 0, 0}, Values.encode("f32be", -0.0f));
        assertThrows(IllegalArgumentException.class, () -> Values.encode("u16be", -1));
        assertThrows(IllegalArgumentException.class, () -> Values.encode("i16be", 32768));
        assertThrows(IllegalArgumentException.class, () -> Values.encode("i16be", 1.0));
        assertThrows(IllegalArgumentException.class, () -> Values.encode("bool", 1));
    }

    @Test void framesRejectDuplicatesTrailingRootsIncompleteAndOversizedInput() throws Exception {
        var frames = frames();
        assertThrows(Exception.class, () -> frames.read(input("{\"a\":1,\"a\":2}\n")));
        assertThrows(Exception.class, () -> frames.read(input("{} {}\n")));
        assertThrows(Exception.class, () -> frames.read(input("{}")));
        assertThrows(Exception.class, () -> new Frames(2, 8, 4).read(input("{}\n")));
        assertNotNull(new Frames(3, 8, 4).read(input("{}\n")));
        assertThrows(Exception.class, () -> new Frames(8, 2, 4)
            .write(new ByteArrayOutputStream(), frames.json.createObjectNode()));
    }

    @Test void actualPlc4xSimulatedDriverReadsThroughSourceContractAndCloses() throws Exception {
        String input = """
            {"version":3,"request_id":1,"operation":{"kind":"describe"}}
            {"version":3,"request_id":2,"operation":{"kind":"open","connection":"fixture","purpose":"collect","settings":{"adapter":"kyubi-plc4x-java","values":{"endpoint":"simulated://localhost","request_timeout_ms":"2000"}},"channels":[{"protocol":{"namespace":"simulated"},"address":"RANDOM/value:INT","encoding":"i16be"}]}}
            {"version":3,"request_id":3,"operation":{"kind":"peer_versions"}}
            {"version":3,"request_id":4,"operation":{"kind":"read","limit":1}}
            {"version":3,"request_id":5,"operation":{"kind":"close"}}
            """;
        var frames = frames();
        var output = new ByteArrayOutputStream();
        try (var bridge = new Main(frames)) { bridge.serve(input(input), output); }
        var replies = input(output.toString(StandardCharsets.UTF_8));
        assertEquals("described", frames.read(replies).path("result").path("kind").asText());
        assertEquals("opened", frames.read(replies).path("result").path("kind").asText());
        var versions = frames.read(replies).path("result");
        assertEquals("peer_versions", versions.path("kind").asText());
        assertFalse(versions.path("versions").isEmpty());
        assertTrue(versions.path("versions").get(0).path("version").isNull());
        var read = frames.read(replies).path("result");
        assertEquals("read", read.path("kind").asText(), read.toString());
        assertEquals(2, read.path("samples").get(0).path("payload").size());
        assertTrue(read.path("samples").get(0).path("source_time_ms").isNull());
        assertEquals("closed", frames.read(replies).path("result").path("kind").asText());
        assertNull(frames.read(replies));
    }

    @Test void unknownSettingsAreRefusedWithoutEchoingValues() throws Exception {
        String input = """
            {"version":3,"request_id":1,"operation":{"kind":"describe"}}
            {"version":3,"request_id":2,"operation":{"kind":"open","connection":"fixture","purpose":"collect","settings":{"adapter":"kyubi-plc4x-java","values":{"endpoint":"simulated://localhost","request_timeout_ms":"2000","unexpected":"never-echo-this"}},"channels":[]}}
            """;
        var output = new ByteArrayOutputStream();
        try (var bridge = new Main(frames())) { bridge.serve(input(input), output); }
        String text = output.toString(StandardCharsets.UTF_8);
        assertFalse(text.contains("never-echo-this"));
        var replies = input(text);
        var frames = frames();
        frames.read(replies);
        assertEquals("configuration", frames.read(replies).path("result").path("reason").asText());
    }

    @Test void setupValidatesWithoutOpeningACollectionSession() throws Exception {
        String text = """
            {"version":3,"request_id":1,"operation":{"kind":"describe"}}
            {"version":3,"request_id":2,"operation":{"kind":"validate","settings":{"adapter":"kyubi-plc4x-java","values":{"endpoint":"simulated://localhost","request_timeout_ms":"2000"}}}}
            {"version":3,"request_id":3,"operation":{"kind":"read","limit":1}}
            """;
        var output = new ByteArrayOutputStream();
        var frames = frames();
        try (var bridge = new Main(frames)) { bridge.serve(input(text), output); }
        var replies = input(output.toString(StandardCharsets.UTF_8));
        assertTrue(frames.read(replies).path("result").path("capabilities").toString().contains("setup"));
        var validated = frames.read(replies).path("result");
        assertEquals("validated", validated.path("kind").asText());
        assertTrue(validated.path("report").path("summary").asText().contains("not been tested"));
        assertEquals("configuration", frames.read(replies).path("result").path("reason").asText());
    }
}
