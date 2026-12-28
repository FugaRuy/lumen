package com.arthenica.ffmpegkit;

public final class FFmpegSession {
    private final ReturnCode code;
    private final String output;
    FFmpegSession(ReturnCode code, String output) { this.code = code; this.output = output; }
    public ReturnCode getReturnCode() { return code; }
    public String getOutput() { return output; }
}
