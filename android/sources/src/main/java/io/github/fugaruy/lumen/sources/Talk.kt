package io.github.fugaruy.lumen.sources

import org.json.JSONObject
import java.io.DataInputStream
import java.io.DataOutputStream
import java.io.EOFException
import java.io.InputStream
import java.io.OutputStream

/**
 * How Lumen, the gate and the boxes talk. A question is a length and JSON; an answer is a length and JSON, then a length
 * and bytes (a picture). The same from Lumen's engine (src/ext.rs) to the gate, and from the gate to a box.
 */
object Talk {
    // The gate to a box
    const val LOAD = 1          // the door, what it is, its file, what it kept → "" or what went wrong
    const val ASK = 2           // one end of a line: a question comes in on it, the answer goes back
    // A box to the gate (the door)
    const val CONNECT = 11      // host, port, time → one end of a line to that server
    const val COOKIES = 12      // address → what the site's own page gave (SiteCheck), and when
    const val KEEP = 13         // what, part, of how many, bytes

    const val MAX_QUESTION = 16_000_000
    const val MAX_ANSWER = 64_000_000

    fun json(s: InputStream, max: Int): JSONObject {
        val d = DataInputStream(s)
        val n = d.readInt()
        if (n !in 2..max) throw EOFException("$n bytes")
        return JSONObject(String(ByteArray(n).also { d.readFully(it) }))
    }
    fun put(s: OutputStream, j: JSONObject) { val b = j.toString().toByteArray(); val d = DataOutputStream(s); d.writeInt(b.size); d.write(b); d.flush() }
    fun put(s: OutputStream, a: Answer) {
        val d = DataOutputStream(s.buffered(64 * 1024))
        val j = a.json.toString().toByteArray()
        d.writeInt(j.size); d.write(j)
        d.writeInt(a.bytes?.size ?: 0); a.bytes?.let { d.write(it) }
        d.flush()
    }
}

/** The answer to one question: words (JSON), or a picture's bytes. */
class Answer(val json: JSONObject, val bytes: ByteArray? = null)

/** Something Lumen says no to, or that can't be done, in words for the screen. */
class Refused(message: String) : Exception(message)
