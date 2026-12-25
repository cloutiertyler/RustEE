//! One description of a record for both directions, as the original's paired `Restore` and
//! `Save` mirror each other field for field: a [`Field`] persists itself through a [`Stream`],
//! which a [`Reader`] fills from a chunk's bytes and an [`Output`] writes from (a [`Measure`]
//! counts). A record read and persisted again is therefore the same bytes by construction, and
//! a record built from the world writes in the layout the reader takes.
//!
//! Variable-length parts are [`List`]s: the count as the file stores it and the elements'
//! bytes, borrowed from the chunk when read; a list built from the world is encoded into a
//! caller's buffer ([`List::encode`]), so nothing allocates.

use core::fmt;
use core::marker::PhantomData;

use crate::{Cursor, Error, STRING_BYTES_MAX, index, writer::Writer};

/// The most elements one list holds; every list in the user's files is far shorter.
pub const LIST_COUNT_MAX: u32 = 1 << 16;

/// Where a record's fields go to or come from.
pub trait Stream<'a> {
    fn u8(&mut self, value: &mut u8) -> Result<(), Error>;
    fn u16(&mut self, value: &mut u16) -> Result<(), Error>;
    fn u32(&mut self, value: &mut u32) -> Result<(), Error>;
    /// A `UString` (`UString::Load`/`Save`): a length with the NUL, the bytes, the NUL; the
    /// value is the text without the NUL.
    fn string(&mut self, value: &mut &'a [u8]) -> Result<(), Error>;
    /// A run of records: reading frames them with `frame` and borrows their bytes into
    /// `bytes`; writing copies `bytes` out.
    fn framed(
        &mut self,
        bytes: &mut &'a [u8],
        frame: &mut dyn FnMut(&mut Reader<'a>) -> Result<(), Error>,
    ) -> Result<(), Error>;
}

/// A value with a place in a record: it persists itself and has the blank value a fresh object
/// starts from.
pub trait Field<'a>: Copy {
    fn blank() -> Self;
    fn persist<S: Stream<'a>>(&mut self, stream: &mut S) -> Result<(), Error>;
}

/// Reads fields from a chunk's bytes.
#[derive(Debug)]
pub struct Reader<'a> {
    pub(crate) cursor: Cursor<'a>,
}

impl<'a> Reader<'a> {
    pub fn new(bytes: &'a [u8]) -> Reader<'a> {
        let reader = Reader { cursor: Cursor { bytes, offset: 0 } };
        assert_eq!(reader.cursor.offset, 0, "from the first byte");
        reader
    }

    /// Whether every byte was read.
    pub fn at_end(&self) -> bool {
        let at_end = self.cursor.at_end();
        assert!(!at_end || index(self.cursor.offset) == self.cursor.bytes.len(), "the last byte");
        at_end
    }
}

impl<'a> Stream<'a> for Reader<'a> {
    fn u8(&mut self, value: &mut u8) -> Result<(), Error> {
        let before = self.cursor.offset;
        *value = self.cursor.u8()?;
        assert_eq!(self.cursor.offset, before + 1, "a byte read");
        Ok(())
    }

    fn u16(&mut self, value: &mut u16) -> Result<(), Error> {
        let bytes = self.cursor.take(2)?;
        *value = u16::from_le_bytes([bytes[0], bytes[1]]);
        assert!(self.cursor.offset >= 2, "a half word read");
        Ok(())
    }

    fn u32(&mut self, value: &mut u32) -> Result<(), Error> {
        let before = self.cursor.offset;
        *value = self.cursor.u32()?;
        assert_eq!(self.cursor.offset, before + 4, "a word read");
        Ok(())
    }

    fn string(&mut self, value: &mut &'a [u8]) -> Result<(), Error> {
        let length = self.cursor.u32()?;
        if length == 0 || length > STRING_BYTES_MAX {
            return Err(Error::Malformed);
        }
        let bytes = self.cursor.take(length)?;
        // Only a string `UString::Save` could have written is taken, so it writes back whole.
        let Some((&0, text)) = bytes.split_last() else { return Err(Error::Malformed) };
        *value = text;
        assert_eq!(text.len() + 1, index(length), "the text and its NUL");
        Ok(())
    }

    fn framed(
        &mut self,
        bytes: &mut &'a [u8],
        frame: &mut dyn FnMut(&mut Reader<'a>) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let start = self.cursor.offset;
        assert!(index(start) <= self.cursor.bytes.len(), "inside the bytes");
        frame(self)?;
        *bytes = &self.cursor.bytes[index(start)..index(self.cursor.offset)];
        assert!(self.cursor.offset >= start, "framed forward");
        Ok(())
    }
}

/// Writes fields into a caller's buffer.
#[derive(Debug)]
pub struct Output<'w> {
    writer: Writer<'w>,
}

impl<'w> Output<'w> {
    pub fn new(bytes: &'w mut [u8]) -> Output<'w> {
        let output = Output { writer: Writer::new(bytes) };
        assert_eq!(output.writer.at, 0, "from the first byte");
        output
    }

    /// The bytes written so far.
    pub fn written(&self) -> u32 {
        assert!(index(self.writer.at) <= self.writer.bytes.len(), "inside the buffer");
        self.writer.at
    }
}

impl Output<'_> {
    /// Runs one write and checks it advanced by exactly `width` bytes.
    fn grown(
        &mut self,
        width: u32,
        write: impl FnOnce(&mut Writer<'_>) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let before = self.writer.at;
        write(&mut self.writer)?;
        assert_eq!(self.writer.at - before, width, "the field's width");
        assert!(index(self.writer.at) <= self.writer.bytes.len(), "inside the buffer");
        Ok(())
    }
}

impl<'a> Stream<'a> for Output<'_> {
    fn u8(&mut self, value: &mut u8) -> Result<(), Error> {
        self.grown(1, |writer| writer.u8(*value))
    }

    fn u16(&mut self, value: &mut u16) -> Result<(), Error> {
        self.grown(2, |writer| writer.u16(*value))
    }

    fn u32(&mut self, value: &mut u32) -> Result<(), Error> {
        self.grown(4, |writer| writer.u32(*value))
    }

    fn string(&mut self, value: &mut &'a [u8]) -> Result<(), Error> {
        let width = u32::try_from(value.len() + 5).map_err(|_| Error::TooLarge)?;
        self.grown(width, |writer| writer.string(value))
    }

    fn framed(
        &mut self,
        bytes: &mut &'a [u8],
        _: &mut dyn FnMut(&mut Reader<'a>) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let width = u32::try_from(bytes.len()).map_err(|_| Error::TooLarge)?;
        self.grown(width, |writer| writer.put(bytes))
    }
}

/// Counts the bytes a record writes, for sizing the output.
#[derive(Debug, Default)]
pub struct Measure {
    pub bytes: u64,
}

impl Measure {
    /// Counts `width` more bytes.
    fn add(&mut self, width: u64) -> Result<(), Error> {
        let before = self.bytes;
        self.bytes = self.bytes.checked_add(width).ok_or(Error::TooLarge)?;
        assert!(self.bytes >= before, "counted forward");
        assert_eq!(self.bytes - before, width, "the field's width");
        Ok(())
    }
}

impl<'a> Stream<'a> for Measure {
    fn u8(&mut self, _: &mut u8) -> Result<(), Error> {
        self.add(1)
    }

    fn u16(&mut self, _: &mut u16) -> Result<(), Error> {
        self.add(2)
    }

    fn u32(&mut self, _: &mut u32) -> Result<(), Error> {
        self.add(4)
    }

    fn string(&mut self, value: &mut &'a [u8]) -> Result<(), Error> {
        if value.len() >= index(STRING_BYTES_MAX) {
            return Err(Error::Malformed);
        }
        self.add(4 + value.len() as u64 + 1)?;
        assert!(self.bytes >= 5, "a length word and a NUL at least");
        Ok(())
    }

    fn framed(
        &mut self,
        bytes: &mut &'a [u8],
        _: &mut dyn FnMut(&mut Reader<'a>) -> Result<(), Error>,
    ) -> Result<(), Error> {
        self.add(bytes.len() as u64)
    }
}

/// The bytes `field` writes.
pub fn measure<'a, F: Field<'a>>(field: &F) -> Result<u32, Error> {
    let mut measure = Measure::default();
    let mut copy = *field;
    copy.persist(&mut measure)?;
    let bytes = u32::try_from(measure.bytes).map_err(|_| Error::TooLarge)?;
    assert_eq!(u64::from(bytes), measure.bytes, "the count fits");
    Ok(bytes)
}

/// Writes `field` into `output`; returns the bytes written.
pub fn write<'a, F: Field<'a>>(field: &F, output: &mut [u8]) -> Result<u32, Error> {
    let mut stream = Output::new(output);
    let mut copy = *field;
    copy.persist(&mut stream)?;
    let written = stream.written();
    assert!(index(written) <= stream.writer.bytes.len(), "inside the output");
    Ok(written)
}

/// Reads one `F` that must end exactly at the last byte.
pub fn read_whole<'a, F: Field<'a>>(bytes: &'a [u8]) -> Result<F, Error> {
    let mut reader = Reader::new(bytes);
    let mut field = F::blank();
    field.persist(&mut reader)?;
    if !reader.at_end() {
        return Err(Error::Malformed);
    }
    assert_eq!(index(reader.cursor.offset), bytes.len(), "every byte read");
    Ok(field)
}

/// An unsigned integer the stream reads and writes directly.
macro_rules! unsigned {
    ($($type:ident),*) => {$(
        impl<'a> Field<'a> for $type {
            fn blank() -> Self {
                let blank: $type = 0;
                assert_eq!(blank, $type::MIN, "zero, the least value");
                blank
            }
            fn persist<S: Stream<'a>>(&mut self, stream: &mut S) -> Result<(), Error> {
                stream.$type(self)?;
                assert!(*self <= $type::MAX, "a value of the width");
                Ok(())
            }
        }
    )*};
}
unsigned!(u8, u16, u32);

impl<'a> Field<'a> for i32 {
    fn blank() -> Self {
        let blank = 0i32;
        assert_eq!(blank.to_le_bytes(), [0; 4], "all bits clear");
        blank
    }
    fn persist<S: Stream<'a>>(&mut self, stream: &mut S) -> Result<(), Error> {
        let mut bits = u32::from_le_bytes(self.to_le_bytes());
        stream.u32(&mut bits)?;
        *self = i32::from_le_bytes(bits.to_le_bytes());
        assert_eq!(u32::from_le_bytes(self.to_le_bytes()), bits, "the same bits");
        Ok(())
    }
}

impl<'a> Field<'a> for f32 {
    fn blank() -> Self {
        let blank = 0.0f32;
        assert_eq!(blank.to_bits(), 0, "positive zero");
        blank
    }
    /// By its bits, so a NaN's payload is written as it was read.
    fn persist<S: Stream<'a>>(&mut self, stream: &mut S) -> Result<(), Error> {
        let mut bits = self.to_bits();
        stream.u32(&mut bits)?;
        *self = f32::from_bits(bits);
        assert_eq!(self.to_bits(), bits, "the same bits");
        Ok(())
    }
}

impl<'a> Field<'a> for &'a [u8] {
    fn blank() -> Self {
        let blank: &'a [u8] = &[];
        assert!(blank.is_empty(), "an empty string");
        blank
    }
    fn persist<S: Stream<'a>>(&mut self, stream: &mut S) -> Result<(), Error> {
        stream.string(self)?;
        assert!(self.len() < index(STRING_BYTES_MAX), "a bounded string");
        Ok(())
    }
}

impl<'a, T: Field<'a>, const N: usize> Field<'a> for [T; N] {
    fn blank() -> Self {
        assert!(N <= 1024, "a fixed run, not a list");
        [T::blank(); N]
    }
    fn persist<S: Stream<'a>>(&mut self, stream: &mut S) -> Result<(), Error> {
        assert!(N <= 1024, "a fixed run, not a list");
        self.iter_mut().try_for_each(|element| element.persist(stream))
    }
}

/// A counted list of `T`: the count word as stored, then the elements. With `SIGNED`, the
/// count is an `i32` and the loaders' `for i < n` makes a negative count an empty list, whose
/// word is still written back as it was.
#[derive(Clone, Copy, PartialEq)]
pub struct List<'a, T, const SIGNED: bool = false> {
    /// The count word as the file holds it.
    pub stored: u32,
    bytes: &'a [u8],
    element: PhantomData<T>,
}

/// What hands a list's elements over one at a time, in order ([`List::filled`]).
pub type Fill<'f, T> = dyn FnMut(&mut dyn FnMut(T)) + 'f;

/// A list behind an `i32` count.
pub type SignedList<'a, T> = List<'a, T, true>;

impl<'a, T: Field<'a>, const SIGNED: bool> List<'a, T, SIGNED> {
    /// An empty list.
    pub const EMPTY: List<'a, T, SIGNED> = List { stored: 0, bytes: &[], element: PhantomData };

    /// How many elements it holds.
    pub fn count(&self) -> u32 {
        let count = element_count::<SIGNED>(self.stored).expect("checked when built");
        assert!(count <= LIST_COUNT_MAX, "a bounded list");
        assert!(count == 0 || !self.bytes.is_empty(), "elements have bytes");
        count
    }

    /// Every element, in file order.
    pub fn iter(&self) -> impl Iterator<Item = T> + use<'a, T, SIGNED> {
        let mut reader = Reader::new(self.bytes);
        let count = self.count();
        assert!(count <= LIST_COUNT_MAX, "a bounded walk");
        (0..count).map(move |_| {
            let mut element = T::blank();
            element.persist(&mut reader).expect("framed when read");
            element
        })
    }

    /// `elements` encoded into `buffer` as a list; the buffer must hold exactly their bytes
    /// ([`measure`] each).
    pub fn encode(elements: &[T], buffer: &'a mut [u8]) -> Result<List<'a, T, SIGNED>, Error> {
        let count = u32::try_from(elements.len()).map_err(|_| Error::TooLarge)?;
        if count > LIST_COUNT_MAX {
            return Err(Error::Malformed);
        }
        let mut output = Output::new(buffer);
        for element in elements {
            let mut copy = *element;
            copy.persist(&mut output)?;
        }
        let written = output.written();
        let bytes: &'a [u8] = &*buffer;
        if index(written) != bytes.len() {
            return Err(Error::Malformed);
        }
        let list = List { stored: count, bytes, element: PhantomData };
        assert_eq!(list.count(), count, "the elements counted");
        Ok(list)
    }

    /// A list of `count` elements that `each` encodes one after another at the front of
    /// `buffer`, returning each one's length, and the rest of the buffer.
    pub fn written(
        count: u32,
        buffer: &'a mut [u8],
        each: &mut dyn FnMut(&mut [u8]) -> Result<u32, Error>,
    ) -> Result<(List<'a, T, SIGNED>, &'a mut [u8]), Error> {
        if count > LIST_COUNT_MAX {
            return Err(Error::TooLarge);
        }
        let mut at = 0usize;
        for _ in 0..count {
            at += index(each(&mut buffer[at..])?);
        }
        let (bytes, rest) = buffer.split_at_mut(at);
        let list = List { stored: count, bytes, element: PhantomData };
        assert_eq!(list.count(), count, "the elements counted");
        assert_eq!(list.bytes.len(), at, "their bytes");
        Ok((list, rest))
    }

    /// The elements `fill` hands over, encoded one after another at the front of `buffer` as a
    /// list, and the rest of the buffer. What does not fit is an error, and `fill` runs on.
    pub fn filled(
        buffer: &'a mut [u8],
        fill: &mut Fill<'_, T>,
    ) -> Result<(List<'a, T, SIGNED>, &'a mut [u8]), Error> {
        let mut output = Output::new(buffer);
        let (mut count, mut failed) = (0u32, None);
        fill(&mut |mut element| {
            if failed.is_some() {
                return;
            }
            failed = if count == LIST_COUNT_MAX {
                Some(Error::TooLarge)
            } else {
                element.persist(&mut output).err()
            };
            count += u32::from(failed.is_none());
        });
        if let Some(error) = failed {
            return Err(error);
        }
        let written = index(output.written());
        let (bytes, rest) = output.writer.bytes.split_at_mut(written);
        let list = List { stored: count, bytes, element: PhantomData };
        assert_eq!(list.count(), count, "the elements counted");
        assert_eq!(list.bytes.len(), written, "their bytes");
        Ok((list, rest))
    }

    /// `elements` encoded one after another at the front of `buffer` as a list, and the rest of
    /// the buffer.
    pub fn gather(
        elements: impl Iterator<Item = T>,
        buffer: &'a mut [u8],
    ) -> Result<(List<'a, T, SIGNED>, &'a mut [u8]), Error> {
        let mut output = Output::new(buffer);
        let mut count = 0u32;
        for mut element in elements {
            if count == LIST_COUNT_MAX {
                return Err(Error::TooLarge);
            }
            element.persist(&mut output)?;
            count += 1;
        }
        let written = index(output.written());
        let buffer = output.writer.bytes;
        let (bytes, rest) = buffer.split_at_mut(written);
        let list = List { stored: count, bytes, element: PhantomData };
        assert_eq!(list.count(), count, "the elements counted");
        assert_eq!(list.bytes.len(), written, "their bytes");
        Ok((list, rest))
    }
}

/// A list prints as its elements, not their bytes.
impl<'a, T: Field<'a> + fmt::Debug, const SIGNED: bool> fmt::Debug for List<'a, T, SIGNED> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_list().entries(self.iter()).finish()
    }
}

/// A run prints as its elements too.
impl<'a, T: Field<'a> + fmt::Debug> fmt::Debug for Run<'a, T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_list().entries(self.iter()).finish()
    }
}

/// The elements a stored count word means.
fn element_count<const SIGNED: bool>(stored: u32) -> Result<u32, Error> {
    let count = if SIGNED && stored >= 1 << 31 { 0 } else { stored };
    if count > LIST_COUNT_MAX {
        return Err(Error::Malformed);
    }
    assert!(count <= stored, "a negative count is no elements");
    Ok(count)
}

impl<'a, T: Field<'a>, const SIGNED: bool> Field<'a> for List<'a, T, SIGNED> {
    fn blank() -> Self {
        let blank = List::EMPTY;
        assert_eq!(blank.stored, 0, "no elements");
        blank
    }
    fn persist<S: Stream<'a>>(&mut self, stream: &mut S) -> Result<(), Error> {
        stream.u32(&mut self.stored)?;
        let count = element_count::<SIGNED>(self.stored)?;
        stream.framed(&mut self.bytes, &mut |reader| {
            for _ in 0..count {
                T::blank().persist(reader)?;
            }
            Ok(())
        })?;
        assert!(count <= LIST_COUNT_MAX, "a bounded list");
        Ok(())
    }
}

/// A run of `T` whose count is stored elsewhere in the record: [`Run::persist_counted`]
/// persists it given that count.
#[derive(Clone, Copy, PartialEq)]
pub struct Run<'a, T> {
    bytes: &'a [u8],
    count: u32,
    element: PhantomData<T>,
}

impl<'a, T: Field<'a>> Run<'a, T> {
    pub const EMPTY: Run<'a, T> = Run { bytes: &[], count: 0, element: PhantomData };

    /// The elements of `list`, their count stored elsewhere.
    pub fn of(list: List<'a, T>) -> Run<'a, T> {
        let run = Run { bytes: list.bytes, count: list.count(), element: PhantomData };
        assert_eq!(run.count, list.stored, "the same elements");
        assert_eq!(run.bytes.len(), list.bytes.len(), "and bytes");
        run
    }

    pub fn count(&self) -> u32 {
        assert!(self.count <= LIST_COUNT_MAX, "a bounded run");
        assert!(self.count == 0 || !self.bytes.is_empty(), "elements have bytes");
        self.count
    }

    /// Every element, in file order.
    pub fn iter(&self) -> impl Iterator<Item = T> + use<'a, T> {
        let list = List::<T> { stored: self.count(), bytes: self.bytes, element: PhantomData };
        assert_eq!(list.count(), self.count, "the same elements");
        list.iter()
    }

    /// `elements` encoded into `buffer`, which must hold exactly their bytes.
    pub fn encode(elements: &[T], buffer: &'a mut [u8]) -> Result<Run<'a, T>, Error> {
        let list = List::<T>::encode(elements, buffer)?;
        let run = Run { bytes: list.bytes, count: list.stored, element: PhantomData };
        assert_eq!(run.count(), list.stored, "the same elements");
        Ok(run)
    }

    /// Persists `count` elements: reading frames them, writing checks the count is this run's.
    pub fn persist_counted<S: Stream<'a>>(
        &mut self,
        stream: &mut S,
        count: u32,
    ) -> Result<(), Error> {
        if count > LIST_COUNT_MAX {
            return Err(Error::Malformed);
        }
        let mut framed = 0u32;
        stream.framed(&mut self.bytes, &mut |reader| {
            for _ in 0..count {
                T::blank().persist(reader)?;
                framed += 1;
            }
            Ok(())
        })?;
        // A writer frames nothing; then the count must be the run's own.
        if framed == count {
            self.count = count;
        } else if self.count != count {
            return Err(Error::Malformed);
        }
        assert_eq!(self.count, count, "the stored count is the run's");
        Ok(())
    }
}

/// Declares a record: a struct whose fields persist in the order they are listed.
macro_rules! record {
    ($(#[$meta:meta])* pub struct $name:ident<$a:lifetime> {
        $($(#[$field_meta:meta])* pub $field:ident: $type:ty,)*
    }) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq)]
        pub struct $name<$a> { $($(#[$field_meta])* pub $field: $type,)* }

        impl<$a> $crate::persist::Field<$a> for $name<$a> {
            fn blank() -> Self {
                let blank = $name { $($field: <$type as $crate::persist::Field<$a>>::blank(),)* };
                assert!(core::mem::size_of::<Self>() > 0, "a record has fields");
                blank
            }
            fn persist<S: $crate::persist::Stream<$a>>(
                &mut self,
                stream: &mut S,
            ) -> Result<(), $crate::Error> {
                $(self.$field.persist(stream)?;)*
                assert!(core::mem::size_of::<Self>() > 0, "a record has fields");
                Ok(())
            }
        }
    };
    ($(#[$meta:meta])* pub struct $name:ident {
        $($(#[$field_meta:meta])* pub $field:ident: $type:ty,)*
    }) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq)]
        pub struct $name { $($(#[$field_meta])* pub $field: $type,)* }

        impl<'a> $crate::persist::Field<'a> for $name {
            fn blank() -> Self {
                let blank = $name { $($field: <$type as $crate::persist::Field<'a>>::blank(),)* };
                assert!(core::mem::size_of::<Self>() > 0, "a record has fields");
                blank
            }
            fn persist<S: $crate::persist::Stream<'a>>(
                &mut self,
                stream: &mut S,
            ) -> Result<(), $crate::Error> {
                $(self.$field.persist(stream)?;)*
                assert!(core::mem::size_of::<Self>() > 0, "a record has fields");
                Ok(())
            }
        }
    };
}
pub(crate) use record;

#[cfg(test)]
mod tests {
    use super::*;

    record! {
        /// A record of every kind of field.
        pub struct Sample<'a> {
            pub byte: u8,
            pub half: u16,
            pub signed: i32,
            pub float: f32,
            pub name: &'a [u8],
            pub pairs: List<'a, [u32; 2]>,
            pub maybe: SignedList<'a, u8>,
        }
    }

    /// A record read from bytes writes the same bytes, measured exactly; a negative signed
    /// count reads as no elements and is written back as stored; a string without its NUL is
    /// refused.
    #[test]
    fn a_record_reads_and_writes_the_same_bytes() {
        let mut bytes = [0u8; 64];
        let mut output = Output::new(&mut bytes);
        // A byte, a half word, a signed word, a float, then the string's length.
        let mut words = [u32::from_le_bytes((-3i32).to_le_bytes()), 1.5f32.to_bits(), 3];
        Stream::u8(&mut output, &mut 7).unwrap();
        Stream::u16(&mut output, &mut 2).unwrap();
        for word in &mut words {
            Stream::u32(&mut output, word).unwrap();
        }
        let length = output.written();
        let mut tail = [b'a', b'b', 0, 1, 0, 0, 0, 5, 0, 0, 0, 6, 0, 0, 0, 0xff, 0xff, 0xff, 0xff];
        bytes[index(length)..index(length) + tail.len()].copy_from_slice(&tail);
        let whole = &bytes[..index(length) + tail.len()];
        let sample: Sample<'_> = read_whole(whole).unwrap();
        assert_eq!((sample.byte, sample.half, sample.signed), (7, 2, -3));
        assert_eq!(sample.name, b"ab");
        assert_eq!(sample.pairs.iter().next(), Some([5, 6]));
        assert_eq!(sample.maybe.count(), 0, "a negative count is empty");
        let mut again = [0u8; 64];
        let written = write(&sample, &mut again).unwrap();
        assert_eq!(written, measure(&sample).unwrap());
        assert_eq!(&again[..index(written)], whole);
        tail[2] = b'c';
        bytes[index(length)..index(length) + tail.len()].copy_from_slice(&tail);
        let refused = read_whole::<Sample<'_>>(&bytes[..index(length) + tail.len()]);
        assert_eq!(refused, Err(Error::Malformed), "no NUL");
    }
}
