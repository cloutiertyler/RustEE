//! The script keywords as `Default.dll` registers them (`FUN_1000c6d0`): each name with its id
//! and the type of its value, which decides how a `Between(a, b)` in it is drawn: an integer
//! from R1, a float from R0 (`notes/random_maps.md` 5.1).

/// What a keyword's value is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Code 100: drawn with `URandomIntegers::Generate`.
    Integer,
    /// Code 101: drawn as `a + (b - a) · NextInSeries / 2^31`.
    Float,
    /// Code 0: a name or a string id, never drawn.
    Text,
}

/// A registered keyword.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Keyword {
    pub name: &'static str,
    pub id: u16,
    pub kind: Kind,
}

const fn keyword(name: &'static str, id: u16, kind: Kind) -> Keyword {
    assert!(!name.is_empty(), "keywords are named");
    assert!(id > 15, "ids above the directives'");
    Keyword { name, id, kind }
}

/// Every keyword, in registration order.
pub const KEYWORDS: [Keyword; 92] = [
    keyword("MaxIntElevation", 100, Kind::Integer),
    keyword("MinIntElevation", 101, Kind::Integer),
    keyword("InitialElevation", 102, Kind::Integer),
    keyword("FlatElevation", 103, Kind::Integer),
    keyword("ElevationScale", 104, Kind::Float),
    keyword("HeightMapChaos", 105, Kind::Float),
    keyword("HeightMapSmoothness", 106, Kind::Float),
    keyword("PercentLand", 200, Kind::Float),
    keyword("LandElevationThreshold", 201, Kind::Integer),
    keyword("WaterBorder", 202, Kind::Integer),
    keyword("RiverWidth", 203, Kind::Integer),
    keyword("CoastalToDeeperWaterPercentage", 204, Kind::Float),
    keyword("TeamGrowth", 205, Kind::Integer),
    keyword("LandfillPercentage", 210, Kind::Float),
    keyword("PlayerInnerRadius", 300, Kind::Float),
    keyword("PlayerOuterRadius", 301, Kind::Float),
    keyword("PlayerPercentFlat", 303, Kind::Float),
    keyword("PlayerTreePercentage", 304, Kind::Float),
    keyword("PlayerFlatChaos", 305, Kind::Float),
    keyword("PlayerFlatClumps", 306, Kind::Integer),
    keyword("PlayerLandChaos", 307, Kind::Float),
    keyword("PlayerLandClumps", 308, Kind::Integer),
    keyword("MaxAngleBetweenTeamMembers", 309, Kind::Float),
    keyword("NeutralInnerRadius", 400, Kind::Float),
    keyword("NeutralOuterRadius", 401, Kind::Float),
    keyword("NumOuterNeutrals", 500, Kind::Integer),
    keyword("OuterNeutralPercentLand", 501, Kind::Float),
    keyword("OuterNeutralPercentFlat", 502, Kind::Float),
    keyword("OuterNeutralTreePercentage", 503, Kind::Float),
    keyword("OuterNeutralLandChaos", 504, Kind::Float),
    keyword("OuterNeutralLandClumps", 505, Kind::Integer),
    keyword("OuterNeutralFlatChaos", 506, Kind::Float),
    keyword("OuterNeutralFlatClumps", 507, Kind::Integer),
    keyword("NumInnerNeutrals", 600, Kind::Integer),
    keyword("InnerNeutralPercentLand", 601, Kind::Float),
    keyword("InnerNeutralPercentFlat", 602, Kind::Float),
    keyword("InnerNeutralTreePercentage", 603, Kind::Float),
    keyword("InnerNeutralLandChaos", 604, Kind::Float),
    keyword("InnerNeutralLandClumps", 605, Kind::Integer),
    keyword("InnerNeutralFlatChaos", 606, Kind::Float),
    keyword("InnerNeutralFlatClumps", 607, Kind::Integer),
    keyword("ForestFreeRadius", 700, Kind::Float),
    keyword("ForestsPerPlayer", 701, Kind::Integer),
    keyword("ForestChaosLevel", 702, Kind::Float),
    keyword("MaxClumpsPerForest", 703, Kind::Integer),
    keyword("ResourceToEdgeDistance", 803, Kind::Integer),
    keyword("ResourceToWaterDistance", 804, Kind::Integer),
    keyword("MaxTreeLoopCount", 704, Kind::Integer),
    keyword("MaximumTreesPerClump", 705, Kind::Integer),
    keyword("DefineForest", 706, Kind::Integer),
    keyword("AvailableForests", 707, Kind::Integer),
    keyword("ResourcePerPlayer", 800, Kind::Integer),
    keyword("ResourcePerNeutralLand", 801, Kind::Integer),
    keyword("MaxResourceElevation", 802, Kind::Integer),
    keyword("MaxTreeElevation", 813, Kind::Integer),
    keyword("ResourcePlacementLimit", 806, Kind::Integer),
    keyword("ResourceSeperation", 814, Kind::Float),
    keyword("ResourceTerrainTexture", 815, Kind::Integer),
    keyword("PlaceResourceInRing", 816, Kind::Integer),
    keyword("DefineHerd", 807, Kind::Integer),
    keyword("DefineRandomHerdSet", 808, Kind::Integer),
    keyword("HerdPerPlayer", 809, Kind::Integer),
    keyword("HerdPerNeutral", 810, Kind::Integer),
    keyword("RandomHerdPerPlayer", 811, Kind::Integer),
    keyword("RandomHerdPerNeutral", 812, Kind::Integer),
    keyword("ConvergentSampleSize", 1100, Kind::Float),
    keyword("ConvergentThreshold", 1101, Kind::Float),
    keyword("MaxLoopCount", 1102, Kind::Integer),
    keyword("MaxIterationsClumpGrowth", 1103, Kind::Integer),
    keyword("FilterHeightMap", 10000, Kind::Integer),
    keyword("TestingLandDistribution", 10001, Kind::Integer),
    keyword("TerrainRegion", 1000, Kind::Integer),
    keyword("TerrainChaos", 1001, Kind::Float),
    keyword("CliffTexture", 1002, Kind::Integer),
    keyword("DeclareRandomMapTerrain", 1003, Kind::Integer),
    keyword("RandomMapTerrainRange", 1004, Kind::Integer),
    keyword("PlaceUnit", 900, Kind::Float),
    keyword("PlaceWall", 901, Kind::Integer),
    keyword("PlaceWorldUnit", 902, Kind::Float),
    keyword("PlaceUnitInRing", 903, Kind::Float),
    keyword("PlaceWorldUnitInRing", 904, Kind::Float),
    keyword("UseMapGenerator", 1104, Kind::Text),
    keyword("StringTableID", 1106, Kind::Text),
    keyword("ShallowsElevation", 209, Kind::Integer),
    keyword("ShallowsWidth", 206, Kind::Integer),
    keyword("MaxShallowConnectionsPerPlayer", 207, Kind::Integer),
    keyword("GenerateShallows", 208, Kind::Integer),
    keyword("AvailableAnimals", 805, Kind::Integer),
    keyword("OuterPushFromMapCenter", 310, Kind::Integer),
    keyword("InnerPushFromMapCenter", 311, Kind::Integer),
    keyword("MinimumStartPositionToMapEdge", 312, Kind::Integer),
    keyword("MapCharacteristics", 1105, Kind::Integer),
];

/// The keyword named `name`, compared exactly.
pub fn find(name: &[u8]) -> Option<&'static Keyword> {
    let found = KEYWORDS.iter().find(|k| k.name.as_bytes() == name);
    assert!(found.is_none_or(|k| k.id > 0));
    assert!(found.is_none_or(|k| k.name.len() == name.len()));
    found
}

#[cfg(test)]
mod tests {
    use super::{KEYWORDS, Kind, find};

    /// Names and ids are unique, and the known types read as the notes say.
    #[test]
    fn keywords_are_unique_and_typed() {
        for (at, keyword) in KEYWORDS.iter().enumerate() {
            assert!(
                KEYWORDS[at + 1..].iter().all(|k| k.name != keyword.name && k.id != keyword.id)
            );
        }
        assert_eq!(find(b"PercentLand").map(|k| k.kind), Some(Kind::Float));
        assert_eq!(find(b"MaxIntElevation").map(|k| k.kind), Some(Kind::Integer));
        assert_eq!(find(b"UseMapGenerator").map(|k| k.kind), Some(Kind::Text));
        assert_eq!(find(b"Nonsense"), None);
    }
}
