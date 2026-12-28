package com.arthenica.ffmpegkit;

public final class ReturnCode {
    private final int value;
    ReturnCode(int value) { this.value = value; }
    public int getValue() { return value; }
    public static boolean isSuccess(ReturnCode c) { return c != null && c.value == 0; }
}
