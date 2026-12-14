use std::{fmt, iter, num, str};
// Reasons why std::ops::RangeInclusive is not used directly instead of writing this one:
// - 0 can't be a valid port in a port range because it means any port. There is no way of
// excluding 0 from RangeInclusive without wrapping it.
// - excluding 0 allows this value to be used as a special one to distinguish the exhausted range
// when iterating.
// - the RangeInclusive doesn't support Display and if printing is needed Debug should be used
// - there is other functionality, such as splitting to sub-ranges, which is also not present
// out of the box for RangeInclusive and needs to be added on top.

// Closed port range `[first, last]`.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub struct PortRange {
    first: u16,
    last: u16,
}

impl PortRange {
    pub fn new(first: u16, last: u16) -> Option<PortRange> {
        if first == 0 || first > last {
            return None;
        }
        Some(PortRange { first, last })
    }
    pub fn first(&self) -> u16 {
        self.first
    }
    pub fn last(&self) -> u16 {
        self.last
    }
    /// Splits the range into exactly `n` non-empty, contiguous sub-ranges.
    /// Returns `None` when `n` is 0 or greater than the number of ports.
    /// The first `number_of_ports % n` sub-ranges contain one extra port.
    pub fn split_into_n(&self, n: usize) -> Option<PortSubRange> {
        let nports = 1usize + self.last as usize - self.first as usize;
        if n == 0 || nports > n {
            return None;
        }
        let (range, remainder) = (nports / n, nports % n);
        Some(PortSubRange {
            first: self.first,
            range: range as u16,
            remainder: remainder as u16,
            remaining: n as u16,
        })
    }
}

impl iter::Iterator for PortRange {
    type Item = u16;

    fn next(&mut self) -> Option<Self::Item> {
        let ret = self.first;
        if self.first < self.last {
            self.first += 1;
            Some(ret)
        } else if self.first != 0 {
            (self.first, self.last) = (0, 0);
            Some(ret)
        } else {
            None
        }
    }
}

impl iter::ExactSizeIterator for PortRange {
    fn len(&self) -> usize {
        if !self.is_empty() {
            1usize + self.last as usize - self.first as usize
        } else {
            0
        }
    }

    fn is_empty(&self) -> bool {
        // If one of them is 0 both are 0 and this means that the range is empty
        self.first == 0
    }
}

impl fmt::Display for PortRange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}-{}", self.first, self.last)
    }
}

impl str::FromStr for PortRange {
    type Err = ParsePortRangeError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let (f, l) = s
            .split_once('-')
            .ok_or(ParsePortRangeError::InvalidFormat)?;
        let first: u16 = f.trim().parse().map_err(ParsePortRangeError::InvalidPort)?;
        let last: u16 = l.trim().parse().map_err(ParsePortRangeError::InvalidPort)?;
        PortRange::new(first, last).ok_or(ParsePortRangeError::InvalidRange(first, last))
    }
}

#[derive(Debug)]
pub enum ParsePortRangeError {
    InvalidFormat,
    InvalidPort(num::ParseIntError),
    InvalidRange(u16, u16),
}

impl fmt::Display for ParsePortRangeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidFormat => write!(f, r#"expected format "<first>-<last>""#),
            Self::InvalidPort(num) => write!(f, "invalid port: {num}"),
            Self::InvalidRange(first, last) => write!(f, r#"invalid range "{first}-{last}""#),
        }
    }
}

impl std::error::Error for ParsePortRangeError {}

////////////////////////////////////////////////////////////////////////////////////////////////////

#[derive(Debug, Clone, Copy)]
pub struct PortSubRange {
    first: u16,
    range: u16,
    remainder: u16,
    remaining: u16,
}

impl iter::Iterator for PortSubRange {
    type Item = PortRange;

    fn next(&mut self) -> Option<Self::Item> {
        if self.remaining == 0 {
            return None;
        }

        let extra = u16::from(self.remainder > 0);
        let len = self.range + extra;

        let first = self.first;
        let last = first + len - 1;

        self.remainder -= extra;
        self.remaining -= 1;
        // Do not increment after the final range. This avoids overflowing
        // when the final port is u16::MAX.
        if self.remaining > 0 {
            self.first = last + 1;
        }

        Some(PortRange { first, last })
    }
}
