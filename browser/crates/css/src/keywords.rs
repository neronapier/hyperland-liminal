/// An enumeration whose variants are CSS keywords. The first one is the default.
macro_rules! keywords {
    ($($(#[$m:meta])* $name:ident { $($(#[$vm:meta])* $v:ident = $k:literal $(| $alias:literal)*),+ $(,)? })+) => {$(
        $(#[$m])*
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
        pub enum $name { $($(#[$vm])* $v),+ }

        impl $name {
            pub const ALL: &'static [Self] = &[$(Self::$v),+];

            /// `keyword` has to be in lower case.
            pub fn from_keyword(keyword: &str) -> Option<Self> {
                match keyword { $($k $(| $alias)* => Some(Self::$v),)+ _ => None }
            }
            pub fn keyword(self) -> &'static str {
                match self { $(Self::$v => $k),+ }
            }
        }

        impl Default for $name {
            fn default() -> Self { Self::ALL[0] }
        }

        impl $crate::css::Css for $name {
            fn write(&self, w: &mut $crate::css::Writer) {
                w.out.push_str(self.keyword());
            }
        }
    )+};
}
pub(crate) use keywords;
