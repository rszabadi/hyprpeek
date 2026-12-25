//! The icons of the apps, as pictures that only have to be copied to the screen.
//!
//! GTK would read a file again for every widget and every time a row moves, and then make the icon
//! smaller each time it draws. And the window would wait for it: some systems even start another
//! program to read an icon.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use gtk::gdk::{MemoryFormat, MemoryTexture, Paintable, Texture, TextureDownloader};
use gtk::gdk_pixbuf::Pixbuf;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, gio, glib};

glib::wrapper! {
    /// An icon that may still be on its way. Until then there is nothing to see.
    pub struct Picture(ObjectSubclass<imp::Picture>) @implements gdk::Paintable;
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Picture {
        pub content: RefCell<Option<Paintable>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Picture {
        const NAME: &'static str = "HyprpeekPicture";
        type Type = super::Picture;
        type Interfaces = (Paintable,);
    }

    impl ObjectImpl for Picture {}

    impl PaintableImpl for Picture {
        fn intrinsic_width(&self) -> i32 {
            let content = self.content.borrow();
            content.as_ref().map_or(0, Paintable::intrinsic_width)
        }

        fn intrinsic_height(&self) -> i32 {
            let content = self.content.borrow();
            content.as_ref().map_or(0, Paintable::intrinsic_height)
        }

        fn snapshot(&self, snapshot: &gdk::Snapshot, width: f64, height: f64) {
            if let Some(content) = &*self.content.borrow() {
                content.snapshot(snapshot, width, height);
            }
        }
    }
}

/// What a file has in it. Any thread may read one, but only the one with the window makes pictures.
struct Pixels {
    bytes: glib::Bytes,
    width: i32,
    height: i32,
    stride: usize,
    has_alpha: bool,
}

impl Pixels {
    fn read(file: &Path, size: i32) -> Option<Self> {
        let pixels = Pixbuf::from_file_at_scale(file, size, size, true).ok()?;
        Some(Self {
            bytes: pixels.read_pixel_bytes(),
            width: pixels.width(),
            height: pixels.height(),
            stride: pixels.rowstride().try_into().ok()?,
            has_alpha: pixels.has_alpha(),
        })
    }

    fn texture(&self) -> Texture {
        let make = |format, bytes, stride| {
            MemoryTexture::new(self.width, self.height, format, bytes, stride).upcast()
        };
        let format = if self.has_alpha {
            MemoryFormat::R8g8b8a8
        } else {
            MemoryFormat::R8g8b8
        };
        let texture: Texture = make(format, &self.bytes, self.stride);
        let mut converter = TextureDownloader::new(&texture);
        let format = MemoryFormat::B8g8r8a8Premultiplied; // the one Cairo draws with
        converter.set_format(format);
        let (bytes, stride) = converter.download_bytes();
        make(format, &bytes, stride)
    }
}

impl Picture {
    /// Read this file on another thread.
    fn new(file: PathBuf, size: i32) -> Self {
        let picture: Self = glib::Object::new();
        let pixels = gio::spawn_blocking(move || Pixels::read(&file, size));
        let this = picture.clone();
        glib::spawn_future_local(async move {
            let texture = pixels.await.ok().flatten().map(|pixels| pixels.texture());
            let content = texture.map(Cast::upcast).or_else(|| missing(size));
            this.imp().content.replace(content);
            this.invalidate_contents();
            if this.intrinsic_width() != this.intrinsic_height() {
                this.invalidate_size(); // otherwise it is drawn as a square
            }
        });
        picture
    }
}

/// GTK's sign for a file that can't be read.
fn missing(size: i32) -> Option<Paintable> {
    let icons = gtk::IconTheme::for_display(&gdk::Display::default()?);
    let (direction, flags) = (gtk::TextDirection::None, gtk::IconLookupFlags::empty());
    let sign = icons.lookup_icon("image-missing", &[], size, 1, direction, flags);
    Some(sign.upcast())
}

thread_local! {
    static PICTURES: RefCell<HashMap<(PathBuf, i32), Picture>> = RefCell::default();
}

/// The icon in this file, `size` real pixels wide and high.
pub fn find(file: &Path, size: i32) -> Picture {
    let new = |(file, size): &(PathBuf, i32)| Picture::new(file.clone(), *size);
    PICTURES.with_borrow_mut(|known| {
        let known = known.entry((file.to_owned(), size));
        known.or_insert_with_key(new).clone()
    })
}
