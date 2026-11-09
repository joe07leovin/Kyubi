package io.kyubi.plc4x;

import com.fasterxml.jackson.databind.JsonNode;
import com.fasterxml.jackson.databind.node.ObjectNode;
import java.io.InputStream;
import java.io.OutputStream;
import java.math.BigInteger;
import java.util.ArrayList;
import java.util.HashSet;
import java.util.List;
import java.util.Properties;
import java.util.Set;
import java.util.TreeMap;
import java.util.concurrent.TimeUnit;
import org.apache.plc4x.java.api.PlcConnection;
import org.apache.plc4x.java.api.PlcDriverManager;
import org.apache.plc4x.java.api.types.PlcResponseCode;

/** A read-only driver bridge. No WAL, host retry, credentials or command engine. */
public final class Main implements AutoCloseable {
    static final int SOURCE_VERSION = 1;
    static final int EXTERNAL_PROTOCOL = 4;
    static final int QUALITY_GOOD = 1;
    private final Frames frames;
    private final PlcDriverManager drivers = PlcDriverManager.getDefault();
    private final Properties identity = new Properties();
    private PlcConnection connection;
    private List<JsonNode> selected = List.of();
    private long requestTimeoutMs;
    private int cursor;
    private boolean described;

    Main(Frames frames) throws Exception {
        this.frames = frames;
        try (var input = Main.class.getResourceAsStream("/bridge.properties")) {
            if (input == null) throw new IllegalArgumentException("missing identity");
            identity.load(input);
        }
    }

    private static void fields(JsonNode node, Set<String> expected) {
        if (!node.isObject()) throw new IllegalArgumentException("shape");
        var actual = new HashSet<String>();
        node.fieldNames().forEachRemaining(actual::add);
        if (!actual.equals(expected)) throw new IllegalArgumentException("fields");
    }

    private ObjectNode result(String kind) {
        return frames.json.createObjectNode().put("kind", kind);
    }

    private ObjectNode failure(String reason) {
        return result("failed").put("reason", reason);
    }

    private ObjectNode dispatch(JsonNode operation) throws Exception {
        String kind = operation.path("kind").asText();
        if (kind.equals("describe")) {
            fields(operation, Set.of("kind"));
            if (described) return failure("configuration");
            described = true;
            var result = result("described").put("id", identity.getProperty("id"))
                .put("version", identity.getProperty("version"));
            result.putArray("capabilities").add("read");
            var protocols = result.putArray("protocols");
            for (String code : drivers.getProtocolCodes().stream().sorted().toList()) {
                protocols.addObject().put("namespace", code).put("code", EXTERNAL_PROTOCOL);
            }
            return result;
        }
        if (!described) return failure("configuration");
        if (kind.equals("open")) {
            fields(operation, Set.of("kind", "settings", "channels"));
            if (connection != null) return failure("configuration");
            JsonNode settings = operation.path("settings");
            fields(settings, Set.of("adapter", "values"));
            if (!settings.path("adapter").asText().equals(identity.getProperty("id"))) {
                return failure("configuration");
            }
            JsonNode values = settings.path("values");
            fields(values, Set.of("endpoint", "request_timeout_ms"));
            String endpoint = values.path("endpoint").textValue();
            if (endpoint == null || endpoint.isBlank()) return failure("configuration");
            requestTimeoutMs = Long.parseLong(values.path("request_timeout_ms").textValue());
            if (requestTimeoutMs <= 0) return failure("configuration");
            String namespace = drivers.getDriverForUrl(endpoint).getProtocolCode();
            JsonNode channels = operation.path("channels");
            if (!channels.isArray()) return failure("configuration");
            var admitted = new ArrayList<JsonNode>();
            var addresses = new HashSet<String>();
            for (JsonNode channel : channels) {
                fields(channel, Set.of("protocol", "address", "encoding"));
                fields(channel.path("protocol"), Set.of("namespace", "code"));
                if (!channel.path("protocol").path("namespace").asText().equals(namespace)
                    || !channel.path("protocol").path("code").isIntegralNumber()
                    || !channel.path("protocol").path("code").canConvertToInt()
                    || channel.path("protocol").path("code").intValue() != EXTERNAL_PROTOCOL
                    || !channel.path("address").isTextual()
                    || channel.path("address").asText().isBlank()
                    || !addresses.add(channel.path("address").asText())) {
                    return failure("configuration");
                }
                // Actual driver type/shape is checked without coercion when read.
                admitted.add(channel.deepCopy());
            }
            connection = drivers.getConnectionFactory().getConnection(endpoint);
            if (!connection.getMetadata().isReadSupported()) {
                close();
                return failure("unsupported");
            }
            selected = List.copyOf(admitted);
            cursor = 0;
            return result("opened");
        }
        if (kind.equals("read")) {
            fields(operation, Set.of("kind", "limit"));
            if (connection == null || selected.isEmpty()) return failure("configuration");
            if (!operation.path("limit").isIntegralNumber()
                || !operation.path("limit").canConvertToInt()) return failure("configuration");
            int limit = operation.path("limit").intValue();
            if (limit <= 0) return failure("configuration");
            int count = Math.min(limit, selected.size());
            var channels = new ArrayList<JsonNode>();
            var builder = connection.readRequestBuilder();
            for (int offset = 0; offset < count; offset++) {
                JsonNode channel = selected.get((cursor + offset) % selected.size());
                channels.add(channel);
                builder.addTagAddress(Integer.toString(offset), channel.path("address").asText());
            }
            var response = builder.build().execute().get(requestTimeoutMs, TimeUnit.MILLISECONDS);
            var result = result("read");
            var samples = result.putArray("samples");
            for (int index = 0; index < channels.size(); index++) {
                String alias = Integer.toString(index);
                if (response.getResponseCode(alias) != PlcResponseCode.OK) {
                    // Never return partial success with missing addresses.
                    return failure(switch (response.getResponseCode(alias).name()) {
                        case "ACCESS_DENIED" -> "authentication";
                        case "NOT_FOUND", "INVALID_ADDRESS", "INVALID_DATATYPE" -> "configuration";
                        default -> "disconnected";
                    });
                }
                if (response.getNumberOfValues(alias) != 1) return failure("unsupported");
                JsonNode channel = channels.get(index);
                byte[] bytes = Values.encode(channel.path("encoding").asText(), response.getObject(alias));
                var sample = samples.addObject();
                sample.set("channel", channel);
                var payload = sample.putArray("payload");
                for (byte b : bytes) payload.add(Byte.toUnsignedInt(b));
                sample.putNull("source_time_ms");
                sample.put("quality", QUALITY_GOOD);
                sample.putNull("status");
            }
            cursor = (cursor + count) % selected.size();
            return result;
        }
        if (kind.equals("close")) {
            fields(operation, Set.of("kind"));
            close();
            return result("closed");
        }
        return failure("unsupported");
    }

    void serve(InputStream input, OutputStream output) throws Exception {
        BigInteger previous = BigInteger.ZERO;
        while (true) {
            JsonNode request = frames.read(input);
            if (request == null) return;
            fields(request, Set.of("version", "request_id", "operation"));
            JsonNode id = request.path("request_id");
            if (!request.path("version").isIntegralNumber()
                || !request.path("version").canConvertToInt()
                || request.path("version").intValue() != SOURCE_VERSION
                || !id.isIntegralNumber() || id.bigIntegerValue().signum() <= 0
                || id.bigIntegerValue().bitLength() > Long.SIZE
                || id.bigIntegerValue().compareTo(previous) <= 0) {
                throw new IllegalArgumentException("correlation");
            }
            previous = id.bigIntegerValue();
            ObjectNode result;
            try {
                result = dispatch(request.path("operation"));
            } catch (IllegalArgumentException | ArithmeticException error) {
                result = failure("configuration");
            } catch (Exception error) {
                result = failure("disconnected");
            }
            var reply = frames.json.createObjectNode().put("version", SOURCE_VERSION);
            reply.set("request_id", id);
            reply.set("result", result);
            frames.write(output, reply);
            if (result.path("kind").asText().equals("closed")
                || result.path("kind").asText().equals("failed")) return;
        }
    }

    @Override public void close() throws Exception {
        if (connection != null) {
            var held = connection;
            connection = null;
            held.close();
        }
    }

    public static void main(String[] args) {
        try {
            var values = new TreeMap<String, Integer>();
            for (int at = 0; at < args.length; at += 2) {
                if (at + 1 >= args.length || values.put(args[at], Integer.parseInt(args[at + 1])) != null) {
                    throw new IllegalArgumentException("arguments");
                }
            }
            if (!values.keySet().equals(Set.of("--request-bytes", "--reply-bytes", "--json-depth"))) {
                throw new IllegalArgumentException("arguments");
            }
            var frames = new Frames(values.get("--request-bytes"), values.get("--reply-bytes"), values.get("--json-depth"));
            try (var bridge = new Main(frames)) { bridge.serve(System.in, System.out); }
        } catch (Exception error) {
            System.err.println("Adapter stopped; check runtime, settings and source-v1 contract. Details withheld.");
            System.exit(1);
        }
    }
}
