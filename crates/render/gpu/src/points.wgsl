// The points whose surfaces are worked out and lit: a sample's own, or a list of see-through layers laid
// out as a picture.

struct Points {
    // 0 for the samples of a band, 1 for layers.
    layers: u32,
    // The first of the list, and the size of the picture.
    first: u32,
    size: vec2u,
}

const LAYER = 10u;

// A layer in a list of words: its record counted from one, its triangle, its sample's place in the band,
// its depth, the next one of its sample counted from one, how much it covers, its light, and a spare one.
const LAYER_RECORD = 0u;
const LAYER_TRIANGLE = 1u;
const LAYER_PLACE = 2u;
const LAYER_DEPTH = 3u;
const LAYER_NEXT = 4u;
const LAYER_COVERS = 5u;
const LAYER_LIGHT = 6u;
