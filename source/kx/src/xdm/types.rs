//! The built-in atomic types XPath 3.1 needs (XSD 1.1), with their derivation.

pub const XS_NAMESPACE: &str = "http://www.w3.org/2001/XMLSchema";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Type {
    AnyAtomic,
    UntypedAtomic,
    String,
    NormalizedString,
    Token,
    Language,
    NmToken,
    Name,
    NcName,
    Id,
    IdRef,
    Entity,
    Boolean,
    Decimal,
    Integer,
    NonPositiveInteger,
    NegativeInteger,
    Long,
    Int,
    Short,
    Byte,
    NonNegativeInteger,
    UnsignedLong,
    UnsignedInt,
    UnsignedShort,
    UnsignedByte,
    PositiveInteger,
    Double,
    Float,
    AnyUri,
    QName,
    Notation,
    Duration,
    YearMonthDuration,
    DayTimeDuration,
    DateTime,
    DateTimeStamp,
    Date,
    Time,
    GYearMonth,
    GYear,
    GMonthDay,
    GDay,
    GMonth,
    HexBinary,
    /// The last one.
    Base64Binary,
}

/// How many types there are.
const COUNT: usize = 46;

/// Each type's name in the xs namespace and the type it is derived from, in the enumeration's order (XSD 1.1 Part
/// 2, section 3: the built-in derivations).
const TYPES: [(Type, &str, Type); COUNT] = [
    (Type::AnyAtomic, "anyAtomicType", Type::AnyAtomic),
    (Type::UntypedAtomic, "untypedAtomic", Type::AnyAtomic),
    (Type::String, "string", Type::AnyAtomic),
    (Type::NormalizedString, "normalizedString", Type::String),
    (Type::Token, "token", Type::NormalizedString),
    (Type::Language, "language", Type::Token),
    (Type::NmToken, "NMTOKEN", Type::Token),
    (Type::Name, "Name", Type::Token),
    (Type::NcName, "NCName", Type::Name),
    (Type::Id, "ID", Type::NcName),
    (Type::IdRef, "IDREF", Type::NcName),
    (Type::Entity, "ENTITY", Type::NcName),
    (Type::Boolean, "boolean", Type::AnyAtomic),
    (Type::Decimal, "decimal", Type::AnyAtomic),
    (Type::Integer, "integer", Type::Decimal),
    (Type::NonPositiveInteger, "nonPositiveInteger", Type::Integer),
    (Type::NegativeInteger, "negativeInteger", Type::NonPositiveInteger),
    (Type::Long, "long", Type::Integer),
    (Type::Int, "int", Type::Long),
    (Type::Short, "short", Type::Int),
    (Type::Byte, "byte", Type::Short),
    (Type::NonNegativeInteger, "nonNegativeInteger", Type::Integer),
    (Type::UnsignedLong, "unsignedLong", Type::NonNegativeInteger),
    (Type::UnsignedInt, "unsignedInt", Type::UnsignedLong),
    (Type::UnsignedShort, "unsignedShort", Type::UnsignedInt),
    (Type::UnsignedByte, "unsignedByte", Type::UnsignedShort),
    (Type::PositiveInteger, "positiveInteger", Type::NonNegativeInteger),
    (Type::Double, "double", Type::AnyAtomic),
    (Type::Float, "float", Type::AnyAtomic),
    (Type::AnyUri, "anyURI", Type::AnyAtomic),
    (Type::QName, "QName", Type::AnyAtomic),
    (Type::Notation, "NOTATION", Type::AnyAtomic),
    (Type::Duration, "duration", Type::AnyAtomic),
    (Type::YearMonthDuration, "yearMonthDuration", Type::Duration),
    (Type::DayTimeDuration, "dayTimeDuration", Type::Duration),
    (Type::DateTime, "dateTime", Type::AnyAtomic),
    (Type::DateTimeStamp, "dateTimeStamp", Type::DateTime),
    (Type::Date, "date", Type::AnyAtomic),
    (Type::Time, "time", Type::AnyAtomic),
    (Type::GYearMonth, "gYearMonth", Type::AnyAtomic),
    (Type::GYear, "gYear", Type::AnyAtomic),
    (Type::GMonthDay, "gMonthDay", Type::AnyAtomic),
    (Type::GDay, "gDay", Type::AnyAtomic),
    (Type::GMonth, "gMonth", Type::AnyAtomic),
    (Type::HexBinary, "hexBinary", Type::AnyAtomic),
    (Type::Base64Binary, "base64Binary", Type::AnyAtomic),
];

// The table follows the enumeration.
const _: () = {
    let mut i = 0;
    while i < TYPES.len() {
        assert!(TYPES[i].0 as usize == i);
        i += 1;
    }
};

impl Type {
    /// Every type, in the enumeration's order.
    pub const ALL: [Type; COUNT] = {
        let mut all = [Type::AnyAtomic; COUNT];
        let mut i = 0;
        while i < TYPES.len() {
            all[i] = TYPES[i].0;
            i += 1;
        }
        all
    };

    /// The name in the xs namespace: "anyAtomicType", "integer", "unsignedShort".
    pub fn local_name(self) -> &'static str {
        TYPES[self as usize].1
    }

    /// The type called local in the xs namespace, when it is one of these.
    pub fn named(local: &str) -> Option<Type> {
        TYPES.iter().find(|t| t.1 == local).map(|t| t.0)
    }

    /// The type it is derived from (anyAtomicType for the primitive types and for itself).
    pub fn base(self) -> Type {
        TYPES[self as usize].2
    }

    /// The primitive type it is derived from: decimal for integer and its subtypes, string for token, ...
    pub fn primitive(self) -> Type {
        let mut t = self;
        while t != Type::AnyAtomic && t.base() != Type::AnyAtomic {
            t = t.base();
        }
        t
    }

    /// True when self is b or derived from it.
    pub fn is_subtype_of(self, b: Type) -> bool {
        if b == Type::AnyAtomic {
            return true;
        }
        let mut a = self;
        loop {
            if a == b {
                return true;
            }
            if a == Type::AnyAtomic {
                return false;
            }
            a = a.base();
        }
    }

    /// decimal, float, double and their subtypes.
    pub fn is_numeric(self) -> bool {
        self == Type::Double || self == Type::Float || self.is_subtype_of(Type::Decimal)
    }

    /// duration and its subtypes.
    pub fn is_duration(self) -> bool {
        self.is_subtype_of(Type::Duration)
    }

    /// xs:hexBinary and xs:base64Binary.
    pub fn is_binary(self) -> bool {
        matches!(self, Type::HexBinary | Type::Base64Binary)
    }

    /// The date/time types (F&O 3.1 section 9.1: dateTime, date, time and the five g types) and their subtypes.
    pub fn is_date_time(self) -> bool {
        matches!(self.primitive(), Type::DateTime | Type::Date | Type::Time | Type::GYearMonth | Type::GYear | Type::GMonthDay | Type::GDay | Type::GMonth)
    }
}
