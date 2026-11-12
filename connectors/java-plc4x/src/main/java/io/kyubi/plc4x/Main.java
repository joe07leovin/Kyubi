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
    static final int SOURCE_VERSION = 3;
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

    // Shared by setup validation and collection. Driver selection remains inside
    // this package; validation parses the URL without opening a PLC connection.
    private String validateSettings(JsonNode settings) throws Exception {
        fields(settings, Set.of("adapter", "values"));
        if (!settings.path("adapter").asText().equals(identity.getProperty("id"))) {
            throw new IllegalArgumentException("adapter");
        }
        JsonNode values = settings.path("values");
        fields(values, Set.of("endpoint", "request_timeout_ms"));
        String endpoint = values.path("endpoint").textValue();
        String timeout = values.path("request_timeout_ms").textValue();
        if (endpoint == null || endpoint.isBlank() || timeout == null
            || Long.parseLong(timeout) <= 0) {
            throw new IllegalArgumentException("settings");
        }
        return drivers.getDriverForUrl(endpoint).getProtocolCode();
    }

    private ObjectNode dispatch(JsonNode operation) throws Exception {
        String kind = operation.path("kind").asText();
        if (kind.equals("describe")) {
            fields(operation, Set.of("kind"));
            if (described) return failure("configuration");
            described = true;
            var result = result("described").put("id", identity.getProperty("id"))
                .put("version", identity.getProperty("version"));
            result.putArray("capabilities").add("read").add("setup");
            var protocols = result.putArray("protocols");
            for (String code : drivers.getProtocolCodes().stream().sorted().toList()) {
                protocols.addObject().put("namespace", code);
            }
            return result;
        }
        if (!described) return failure("configuration");
        // This is session evidence, not a PLC read or a guessed driver release.
        // A peer that announces no release/version stays unknown; do not infer it from the driver.
        if (kind.equals("peer_versions")) {
            fields(operation, Set.of("kind"));
            if (connection == null) return failure("configuration");
            var reply = result("peer_versions");
            var observations = reply.putArray("versions");
            try (var input = Main.class.getResourceAsStream("/versions.json")) {
                for (var rule : frames.json.readTree(input).path("speaks"))
                    observations.addObject().put("label", rule.path("label").asText()).putNull("version");
            }
            return reply;
        }
        if (kind.equals("validate")) {
            fields(operation, Set.of("kind", "settings"));
            validateSettings(operation.path("settings"));
            var result = result("validated");
            var report = result.putObject("report");
            report.put("summary", "Settings accepted; connection has not been tested");
            report.putArray("details").addArray().add("Scope")
                .add("Driver and request policy validated locally; no PLC session opened");
            return result;
        }
        if (kind.equals("open")) {
            fields(operation, Set.of("kind", "connection", "purpose", "settings", "channels"));
            if (connection != null) return failure("configuration");
            if (!operation.path("connection").isTextual()
                || operation.path("connection").textValue().isBlank()) return failure("configuration");
            // This package provides polling collection only. Other purposes must
            // not accidentally start collection or claim unsupported capabilities.
            if (!operation.path("purpose").asText().equals("collect")) return failure("unsupported");
            JsonNode settings = operation.path("settings");
            String namespace = validateSettings(settings);
            JsonNode values = settings.path("values");
            String endpoint = values.path("endpoint").textValue();
            requestTimeoutMs = Long.parseLong(values.path("request_timeout_ms").textValue());
            JsonNode channels = operation.path("channels");
            if (!channels.isArray()) return failure("configuration");
            var admitted = new ArrayList<JsonNode>();
            var addresses = new HashSet<String>();
            for (JsonNode channel : channels) {
                fields(channel, Set.of("protocol", "address", "encoding"));
                fields(channel.path("protocol"), Set.of("namespace"));
                if (!channel.path("protocol").path("namespace").asText().equals(namespace)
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
            return result("opened").put("link", "up");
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
            System.err.println("Adapter stopped; check runtime, settings and source-v3 contract. Details withheld.");
            System.exit(1);
        }
    }
}
