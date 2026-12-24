#!/usr/bin/env python3
"""Makes a copy of Slint's drawing engine (from cargo's own download) with one change, for the Android build:
an icon in one colour is made once and shared, instead of again for every row that comes into view.

    python3 patches/slint.py OUT      then:  cargo … --config "patch.crates-io.i-slint-renderer-skia.path='OUT'"  (build.yml does this)

Slint's code itself isn't kept in this repository. The change fails loudly when a new version looks different."""
import glob, os, re, shutil, subprocess, sys

out = os.path.abspath(sys.argv[1])
here = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
lock = open(os.path.join(here, "Cargo.lock")).read()
version = re.search(r'name = "i-slint-core"\nversion = "([^"]+)"', lock).group(1)
home = os.environ.get("CARGO_HOME", os.path.expanduser("~/.cargo"))
find = lambda: glob.glob(f"{home}/registry/src/*/i-slint-renderer-skia-{version}")
if not find():
    subprocess.run(["cargo", "fetch"], cwd=here, check=True)
shutil.rmtree(out, ignore_errors=True)
shutil.copytree(find()[0], out)

p = os.path.join(out, "itemrenderer.rs")
s = open(p).read()

def sub(a, b):
    global s
    if s.count(a) != 1:
        sys.exit(f"patches/slint.py: Slint {version} looks different here:\n{a}")
    s = s.replace(a, b)

sub("""                let image = item.source();
                super::cached_image::as_skia_image(""", """                let image = item.source();
                // (Lumen) Known already in this size and colour?
                let known = {
                    let size = item.target_size() * scale_factor;
                    let inner = <&i_slint_core::ImageInner>::from(&image);
                    match (inner, item.colorize(), self.canvas.direct_context()) {
                        (i_slint_core::ImageInner::Svg(_), Brush::SolidColor(c), Some(gr)) if !c.eq(&Color::default()) => {
                            i_slint_core::graphics::ImageCacheKey::new(inner)
                                .filter(|k| !matches!(k, i_slint_core::graphics::ImageCacheKey::Invalid))
                                .map(|k| (gr.id(), (k, size.width as u32, size.height as u32, (transform_scale * 100.) as u32, c.as_argb_encoded())))
                        }
                        _ => None,
                    }
                };
                if let Some((ctx, key)) = &known {
                    if let Some(i) = ICONS.with_borrow(|i| (i.0 == Some(*ctx)).then(|| i.1.get(key).cloned()).flatten()) {
                        return Some(i);
                    }
                }
                let made = super::cached_image::as_skia_image(""")
sub("""                    } else {
                        Some(skia_image)
                    }
                })
            },""", """                    } else {
                        Some(skia_image)
                    }
                });
                if let (Some((ctx, key)), Some(i)) = (known, &made) {
                    ICONS.with_borrow_mut(|icons| {
                        // A new window has a new context: the old pictures belong to the old one.
                        if icons.0 != Some(ctx) || icons.1.len() > 600 {
                            icons.1.clear();
                            icons.0 = Some(ctx);
                        }
                        icons.1.insert(key, i.clone());
                    });
                }
                made
            },""")
sub("""pub struct SkiaItemRenderer<'a> {""", """type IconKey = (i_slint_core::graphics::ImageCacheKey, u32, u32, u32, u32);
thread_local! {
    /// (Lumen) Icons in one colour, for the context they were made in.
    static ICONS: std::cell::RefCell<(Option<skia_safe::gpu::ganesh::DirectContextId>, std::collections::HashMap<IconKey, skia_safe::Image>)> = std::cell::RefCell::new((None, Default::default()));
}

pub struct SkiaItemRenderer<'a> {""")
# …and they're let go together with everything else on the graphics chip. (Kept longer, they would be thrown out of the
# next window's memory, and take its pictures with them: a black video after going to another app and back.)
sub("""pub struct SkiaItemRenderer<'a> {""", """pub(crate) fn forget_icons() {
    ICONS.with_borrow_mut(|i| { i.1.clear(); i.0 = None; });
}

pub struct SkiaItemRenderer<'a> {""")
open(p, "w").write(s)

p = os.path.join(out, "lib.rs")
s = open(p).read()
sub("""        self.image_cache.clear_all();
        self.layer_cache.clear_all();""", """        itemrenderer::forget_icons();
        self.image_cache.clear_all();
        self.layer_cache.clear_all();""")
open(p, "w").write(s)
print(f"Slint {version}: drawing engine with shared icons in {out}")
