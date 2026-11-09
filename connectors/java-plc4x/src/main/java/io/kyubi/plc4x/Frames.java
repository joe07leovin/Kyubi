package io.kyubi.plc4x;

import com.fasterxml.jackson.core.JsonFactory;
import com.fasterxml.jackson.core.StreamReadConstraints;
import com.fasterxml.jackson.core.StreamReadFeature;
import com.fasterxml.jackson.databind.JsonNode;
import com.fasterxml.jackson.databind.ObjectMapper;
import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;

/** source-v1 newline frames, with explicit host-provided capacities. */
final class Frames {
    final ObjectMapper json;
    private final int inputBytes;
    private final int outputBytes;

    Frames(int inputBytes, int outputBytes, int jsonDepth) {
        if (inputBytes <= 0 || outputBytes <= 0 || jsonDepth <= 0) {
            throw new IllegalArgumentException("invalid frame capacity");
        }
        this.inputBytes = inputBytes;
        this.outputBytes = outputBytes;
        json = new ObjectMapper(JsonFactory.builder()
            .enable(StreamReadFeature.STRICT_DUPLICATE_DETECTION)
            .streamReadConstraints(StreamReadConstraints.builder()
                .maxNestingDepth(jsonDepth).maxStringLength(inputBytes)
                .maxNumberLength(inputBytes).build()).build());
    }

    JsonNode read(InputStream input) throws IOException {
        var frame = new ByteArrayOutputStream();
        while (true) {
            int next = input.read();
            if (next == -1) {
                if (frame.size() == 0) return null;
                throw new IOException("incomplete frame");
            }
            if (frame.size() >= inputBytes) throw new IOException("input capacity");
            if (next == '\n') {
                // readTree alone may ignore a second root token.
                try (var parser = json.createParser(frame.toByteArray())) {
                    JsonNode result = json.readTree(parser);
                    if (result == null || parser.nextToken() != null) {
                        throw new IOException("invalid frame");
                    }
                    return result;
                }
            }
            frame.write(next);
        }
    }

    void write(OutputStream output, JsonNode value) throws IOException {
        // All output shapes are bounded by selected input channels and fixed-width values.
        byte[] bytes = json.writeValueAsBytes(value);
        if (bytes.length >= outputBytes) throw new IOException("output capacity");
        output.write(bytes);
        output.write('\n');
        output.flush();
    }
}
