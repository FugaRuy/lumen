package io.github.fugaruy.lumen;

import android.graphics.Bitmap;
import android.graphics.Color;
import android.graphics.Matrix;
import android.graphics.pdf.PdfRenderer;
import android.os.ParcelFileDescriptor;

import java.io.ByteArrayOutputStream;
import java.io.File;

/** Pages of a PDF, drawn by Android itself, and pictures only Android can read (app/src/jvm.rs). */
final class Pdf {
    private Pdf() {}

    private static PdfRenderer book;
    private static String which = "";

    /** The same PDF stays open between pages. */
    private static PdfRenderer open(String path) throws Exception {
        File f = new File(path);
        String now = path + ":" + f.lastModified() + ":" + f.length();
        if (book != null && now.equals(which)) return book;
        if (book != null) { try { book.close(); } catch (Exception ignored) {} book = null; }
        ParcelFileDescriptor fd = ParcelFileDescriptor.open(f, ParcelFileDescriptor.MODE_READ_ONLY);
        try { book = new PdfRenderer(fd); } catch (Exception e) { fd.close(); throw e; }
        which = now;
        return book;
    }

    /** How many pages; -1 = it has a password, -2 = it can't be read. */
    static synchronized int pages(String path) {
        try { return open(path).getPageCount(); } catch (SecurityException e) { return -1; } catch (Throwable e) { return -2; }
    }

    /** An AVIF, a HEIC or something enormous as a JPEG (a PNG when you can see through it). Null = this phone can't read it either. */
    static byte[] picture(byte[] b) {
        try {
            // (a picture of 100 megapixels comes in half or a quarter of its size: more than any screen shows)
            android.graphics.BitmapFactory.Options o = new android.graphics.BitmapFactory.Options();
            o.inJustDecodeBounds = true;
            android.graphics.BitmapFactory.decodeByteArray(b, 0, b.length, o);
            o.inSampleSize = 1;
            while ((long) o.outWidth * o.outHeight / o.inSampleSize / o.inSampleSize > 32_000_000L) o.inSampleSize *= 2;
            o.inJustDecodeBounds = false;
            Bitmap p = android.graphics.BitmapFactory.decodeByteArray(b, 0, b.length, o);
            if (p == null) return null;
            ByteArrayOutputStream out = new ByteArrayOutputStream(1 << 19);
            if (p.getConfig() == Bitmap.Config.HARDWARE) p = p.copy(Bitmap.Config.ARGB_8888, false);
            p.compress(p.hasAlpha() ? Bitmap.CompressFormat.PNG : Bitmap.CompressFormat.JPEG, 94, out);
            p.recycle();
            return out.toByteArray();
        } catch (Throwable e) { android.util.Log.w("Lumen", "picture: " + e); return null; }
    }

    /** One page as a JPEG, `width` dots wide. Null = it can't be drawn. */
    static synchronized byte[] page(String path, int n, int width) {
        try (PdfRenderer.Page p = open(path).openPage(n)) {
            float s = (float) width / Math.max(1, p.getWidth());
            int h = Math.max(1, Math.min(8192, Math.round(p.getHeight() * s)));
            Bitmap b = Bitmap.createBitmap(width, h, Bitmap.Config.ARGB_8888);
            b.eraseColor(Color.WHITE);
            Matrix m = new Matrix();
            m.setScale(s, (float) h / Math.max(1, p.getHeight()));
            p.render(b, null, m, PdfRenderer.Page.RENDER_MODE_FOR_DISPLAY);
            ByteArrayOutputStream out = new ByteArrayOutputStream(1 << 19);
            b.compress(Bitmap.CompressFormat.JPEG, 93, out);
            b.recycle();
            return out.toByteArray();
        } catch (Throwable e) { android.util.Log.w("Lumen", "PDF page " + n + ": " + e); return null; }
    }
}
