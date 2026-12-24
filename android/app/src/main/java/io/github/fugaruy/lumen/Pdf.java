package io.github.fugaruy.lumen;

import android.graphics.Bitmap;
import android.graphics.Color;
import android.graphics.Matrix;
import android.graphics.pdf.PdfRenderer;
import android.os.ParcelFileDescriptor;

import java.io.ByteArrayOutputStream;
import java.io.File;

/** Pages of a PDF, drawn by Android itself (app/src/jvm.rs, pdf_pages and pdf_page). */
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
