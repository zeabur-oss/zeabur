//! A list that was read, with what of it was not.

/// What a read of a list gave: the items, and why each other part was not read. `U` is that why.
///
/// It is no list by itself, so that nobody takes the items for all there is: the code that uses it
/// says whether it needs all of them.
#[derive(Debug, Clone, PartialEq, Eq)]
#[must_use]
pub struct Listed<T, U> {
    items: Vec<T>,
    unread: Vec<U>,
}

impl<T, U> Listed<T, U> {
    /// `items`, and the parts that were not read.
    pub const fn new(items: Vec<T>, unread: Vec<U>) -> Self {
        Self { items, unread }
    }

    /// Every item, for code that writes, deletes or says that all is well.
    ///
    /// # Errors
    ///
    /// The first part that was not read.
    pub fn complete(self) -> Result<Vec<T>, U> {
        self.unread.into_iter().next().map_or(Ok(self.items), Err)
    }

    /// The items that were read and what was not, for code that shows both.
    #[must_use]
    pub fn partial(self) -> (Vec<T>, Vec<U>) {
        (self.items, self.unread)
    }
}

impl<T, U> FromIterator<Result<T, U>> for Listed<T, U> {
    fn from_iter<I: IntoIterator<Item = Result<T, U>>>(read: I) -> Self {
        let mut listed = Self::new(Vec::new(), Vec::new());
        for one in read {
            match one {
                Ok(item) => listed.items.push(item),
                Err(why) => listed.unread.push(why),
            }
        }
        listed
    }
}
