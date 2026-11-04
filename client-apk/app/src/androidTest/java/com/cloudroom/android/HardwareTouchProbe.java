package com.cloudroom.android;

import java.io.FileOutputStream;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;

/** Ephemeral shell-only UHID touchscreen used to exercise InputReader, unlike UiAutomation injection. */
public final class HardwareTouchProbe {
    public static void main(String[] args) throws Exception {
        byte[] descriptor = new byte[] {
            0x05,0x0d,0x09,0x04,(byte)0xa1,0x01,0x09,0x22,(byte)0xa1,0x02,
            0x09,0x42,0x15,0x00,0x25,0x01,0x75,0x01,(byte)0x95,0x01,(byte)0x81,0x02,
            0x75,0x07,(byte)0x95,0x01,(byte)0x81,0x03,
            0x09,0x51,0x75,0x08,(byte)0x95,0x01,0x25,0x7f,(byte)0x81,0x02,
            0x05,0x01,0x09,0x30,0x16,0x00,0x00,0x26,0x37,0x04,0x75,0x10,(byte)0x95,0x01,(byte)0x81,0x02,
            0x09,0x31,0x26,0x5f,0x09,(byte)0x81,0x02,(byte)0xc0,
            0x05,0x0d,0x09,0x54,0x15,0x00,0x25,0x01,0x75,0x08,(byte)0x95,0x01,(byte)0x81,0x02,(byte)0xc0
        };
        int x = args.length > 0 ? Integer.parseInt(args[0]) : 0, y = args.length > 1 ? Integer.parseInt(args[1]) : 0;
        try (FileOutputStream out = new FileOutputStream("/dev/uhid")) {
            ByteBuffer create = ByteBuffer.allocate(4380).order(ByteOrder.LITTLE_ENDIAN);
            create.putInt(11); create.put("Cloudroom Touch Test".getBytes("US-ASCII"));
            create.position(4+128+64+64); create.putShort((short)descriptor.length).putShort((short)3);
            create.putInt(0x18d1).putInt(0x5030).putInt(1).putInt(0).put(descriptor);
            out.write(create.array()); out.flush(); Thread.sleep(args.length > 2 ? Integer.parseInt(args[2]) : 1200);
            if (args.length == 0) {
                System.out.println("READY"); System.out.flush();
                java.io.BufferedReader commands = new java.io.BufferedReader(new java.io.InputStreamReader(System.in));
                String command;
                while ((command = commands.readLine()) != null && !command.equals("STOP")) {
                    String[] point = command.split(":");
                    if (point[0].equals("DOWN") || point[0].equals("UP")) {
                        x = Integer.parseInt(point[1]); y = Integer.parseInt(point[2]);
                        report(out, point[0].equals("DOWN"), x, y);
                        System.out.println(point[0]); System.out.flush();
                    } else {
                        x = Integer.parseInt(point[0]); y = Integer.parseInt(point[1]);
                        report(out, true, x, y); Thread.sleep(point.length > 2 ? Integer.parseInt(point[2]) : 60); report(out, false, x, y);
                        System.out.println("TAP"); System.out.flush();
                    }
                }
            } else { report(out, true, x, y); Thread.sleep(120); report(out, false, x, y); }
            Thread.sleep(500);
            out.write(new byte[] {1,0,0,0}); out.flush();
        }
        System.out.println("UHID tap complete");
    }
    private static void report(FileOutputStream out, boolean down, int x, int y) throws Exception {
        ByteBuffer input = ByteBuffer.allocate(4+2+7).order(ByteOrder.LITTLE_ENDIAN);
        input.putInt(12).putShort((short)7).put((byte)(down?1:0)).put((byte)0).putShort((short)x).putShort((short)y).put((byte)(down?1:0));
        out.write(input.array()); out.flush();
    }
}
