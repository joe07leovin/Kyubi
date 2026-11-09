import java.io.*;
import java.net.*;

/** Disposable, read-only Modbus TCP test server. No production device access. */
public class ModbusFixture {
    private static final int MAX_PDU = 253; // Modbus application protocol limit.
    private static final int FIRST_REGISTER = 42; // Independent test expectation.
    public static void main(String[] args) throws Exception {
        try (var server = new ServerSocket(Integer.parseInt(args[0]))) {
            System.out.println("fixture ready");
            while (true) {
                try (var client = server.accept()) {
                    var input = new DataInputStream(client.getInputStream());
                    var output = new DataOutputStream(client.getOutputStream());
                    while (true) {
                        int transaction;
                        try { transaction = input.readUnsignedShort(); }
                        catch (EOFException end) { break; }
                        int protocol = input.readUnsignedShort();
                        int length = input.readUnsignedShort();
                        if (protocol != 0 || length <= 1 || length > MAX_PDU + 1) break;
                        int unit = input.readUnsignedByte();
                        byte[] pdu = input.readNBytes(length - 1);
                        if (pdu.length != length - 1) break;
                        byte[] response;
                        int function = Byte.toUnsignedInt(pdu[0]);
                        if ((function == 3 || function == 4) && pdu.length == 5) {
                            int count = (Byte.toUnsignedInt(pdu[3]) << Byte.SIZE) | Byte.toUnsignedInt(pdu[4]);
                            if (count <= 0 || count > 125) break; // Protocol maximum register count.
                            var bytes = new ByteArrayOutputStream();
                            var values = new DataOutputStream(bytes);
                            values.writeByte(function);
                            values.writeByte(count * Short.BYTES);
                            for (int index = 0; index < count; index++) values.writeShort(FIRST_REGISTER + index);
                            response = bytes.toByteArray();
                        } else {
                            response = new byte[] {(byte) (function | 0x80), 1}; // Illegal function.
                        }
                        output.writeShort(transaction);
                        output.writeShort(0);
                        output.writeShort(response.length + 1);
                        output.writeByte(unit);
                        output.write(response);
                        output.flush();
                    }
                }
            }
        }
    }
}
