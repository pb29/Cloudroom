package com.cloudroom.android;

import java.io.*;
import java.nio.*;
import java.util.*;

/** USB HID keyboard fixture. Not packaged in the production APK. */
public final class HardwareKeyboardProbe {
    private static int modifiers;
    private static final Set<Integer> keys = new LinkedHashSet<>();
    public static void main(String[] args) throws Exception {
        byte[] descriptor = new byte[] {
            0x05,0x01,0x09,0x06,(byte)0xa1,0x01,
            0x05,0x07,0x19,(byte)0xe0,0x29,(byte)0xe7,0x15,0x00,0x25,0x01,0x75,0x01,(byte)0x95,0x08,(byte)0x81,0x02,
            (byte)0x95,0x01,0x75,0x08,(byte)0x81,0x03,
            (byte)0x95,0x06,0x75,0x08,0x15,0x00,0x25,0x65,0x05,0x07,0x19,0x00,0x29,0x65,(byte)0x81,0x00,(byte)0xc0
        };
        try (FileOutputStream out = new FileOutputStream("/dev/uhid")) {
            ByteBuffer create = ByteBuffer.allocate(4380).order(ByteOrder.LITTLE_ENDIAN);
            create.putInt(11).put("Cloudroom Keyboard Test".getBytes("US-ASCII"));
            create.position(260); create.putShort((short)descriptor.length).putShort((short)3);
            create.putInt(0x18d1).putInt(0x5031).putInt(1).putInt(0).put(descriptor);
            out.write(create.array()); out.flush(); Thread.sleep(1200);
            System.out.println("READY"); System.out.flush();
            BufferedReader commands = new BufferedReader(new InputStreamReader(System.in));
            String command;
            while ((command = commands.readLine()) != null && !command.equals("STOP")) {
                String[] parts = command.split(":"); int key = Integer.parseInt(parts[1]);
                if (parts[0].equals("TAP")) { set(out, key, true); Thread.sleep(60); set(out, key, false); }
                else set(out, key, parts[0].equals("DOWN"));
                System.out.println(parts[0]); System.out.flush();
            }
            modifiers = 0; keys.clear(); report(out);
            out.write(new byte[]{1,0,0,0}); out.flush();
        }
    }
    private static void set(FileOutputStream out, int key, boolean down) throws Exception {
        if (key >= 224 && key <= 231) { if (down) modifiers |= 1 << (key-224); else modifiers &= ~(1 << (key-224)); }
        else if (down) keys.add(key); else keys.remove(key);
        report(out);
    }
    private static void report(FileOutputStream out) throws Exception {
        ByteBuffer event = ByteBuffer.allocate(14).order(ByteOrder.LITTLE_ENDIAN);
        event.putInt(12).putShort((short)8).put((byte)modifiers).put((byte)0);
        for (int key : keys) if (event.hasRemaining()) event.put((byte)key);
        out.write(event.array()); out.flush();
    }
}
