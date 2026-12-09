#define RS "RootConstants(num32BitConstants=13, b0), SRV(t0), SRV(t1), UAV(u0)"

cbuffer Layout : register(b0) {
    uint primitives; uint vertexDwords; uint groupBytes; uint geometrySliceBytes;
    uint tiles; uint indexSliceBytes; uint prefixOffset; uint drawOffset;
    uint sourceOffset; uint sourceStride; uint directGroups;
    uint geometryLow; uint geometryHigh;
};
ByteAddressBuffer geometry : register(t0);
ByteAddressBuffer dispatchArgs : register(t1);
RWByteAddressBuffer work : register(u0);
groupshared uint totals[128];
groupshared uint chunkTotals[16];
groupshared uint visibility[4];

// Each 128-triangle tile holds its count (then its output prefix) and
// four visibility words. The scatter pass can skip rejected records
// without loading their geometry or synchronizing its threads.
#define TILE_BYTES 20

uint scan(uint lane, uint value) {
    totals[lane] = value;
    GroupMemoryBarrierWithGroupSync();
    // Scan 16 independent runs, then scan their totals. Only three
    // group-wide rendezvous are needed, regardless of the wave size.
    if (lane < 16) {
        uint sum = 0;
        [unroll]
        for (uint i = 0; i < 8; ++i) {
            uint at = lane * 8 + i;
            uint count = totals[at];
            totals[at] = sum;
            sum += count;
        }
        chunkTotals[lane] = sum;
    }
    GroupMemoryBarrierWithGroupSync();
    if (lane == 0) {
        uint sum = 0;
        [unroll]
        for (uint i = 0; i < 16; ++i) {
            uint count = chunkTotals[i];
            chunkTotals[i] = sum;
            sum += count;
        }
    }
    GroupMemoryBarrierWithGroupSync();
    return totals[lane] + chunkTotals[lane / 8];
}

[RootSignature(RS)]
[numthreads(128, 1, 1)]
void main(uint3 group : SV_GroupID, uint lane : SV_GroupIndex) {
    uint record = group.y;
    uint groups = sourceStride == 0 ? directGroups : dispatchArgs.Load(sourceOffset + record * sourceStride);
    uint triangleCount = min(groups * primitives, tiles * 128);
    uint activeTiles = (triangleCount + 127) / 128;
    uint tileMetadata = prefixOffset + record * tiles * TILE_BYTES;
#if PHASE == 1
    // Each lane owns a contiguous range so the scan preserves triangle order.
    uint chunk = (activeTiles + 127) / 128;
    uint start = lane * chunk;
    uint end = min(start + chunk, activeTiles);
    uint sum = 0;
    for (uint tile = start; tile < end; ++tile) sum += work.Load(tileMetadata + tile * TILE_BYTES);
    uint before = scan(lane, sum);
    for (uint tile = start; tile < end; ++tile) {
        uint at = tileMetadata + tile * TILE_BYTES;
        uint count = work.Load(at);
        work.Store(at, before);
        before += count;
    }
    if (lane == 127) {
        uint low = geometryLow + record * geometrySliceBytes;
        uint at = drawOffset + record * 32;
        work.Store2(at, uint2(low, geometryHigh + uint(low < geometryLow)));
        work.Store4(at + 8, uint4(before * 3, 1, record * (indexSliceBytes / 4), 0));
        work.Store(at + 24, 0);
    }
#else
    // Keep the launch bounded even when the argument names only a few
    // groups in a scratch slice sized for many more.
    for (uint tile = group.x; tile < activeTiles; tile += min(tiles, 128)) {
        uint triangleId = tile * 128 + lane;
        uint at = tileMetadata + tile * TILE_BYTES;
        uint word = lane / 32;
        uint bit = 1u << (lane % 32);
#if PHASE == 0
        if (lane < 4) visibility[lane] = 0;
        GroupMemoryBarrierWithGroupSync();
        if (triangleId < triangleCount) {
            uint geometryAt = record * geometrySliceBytes
                + (triangleId / primitives) * groupBytes + (triangleId % primitives) * 4;
            if (geometry.Load(geometryAt) != 0) InterlockedOr(visibility[word], bit);
        }
        GroupMemoryBarrierWithGroupSync();
        if (lane == 0) {
            uint4 mask = uint4(visibility[0], visibility[1], visibility[2], visibility[3]);
            uint4 counts = countbits(mask);
            work.Store(at, counts.x + counts.y + counts.z + counts.w);
            work.Store4(at + 4, mask);
        }
        GroupMemoryBarrierWithGroupSync();
#else
        uint maskWord = work.Load(at + 4 + word * 4);
        if ((maskWord & bit) != 0) {
            uint before = countbits(maskWord & (bit - 1));
            [unroll]
            for (uint earlier = 0; earlier < 3; ++earlier) {
                if (earlier < word) before += countbits(work.Load(at + 4 + earlier * 4));
            }
            uint meshGroup = triangleId / primitives;
            uint geometryAt = record * geometrySliceBytes
                + meshGroup * groupBytes + (triangleId % primitives) * 4;
            uint packed = geometry.Load(geometryAt);
            uint indexAt = record * indexSliceBytes + (work.Load(at) + before) * 12;
            // Indices encode a dword offset relative to the geometry slice
            // bound by the draw's root SRV.
            uint base = (1u << 28) + meshGroup * (groupBytes / 4) + primitives;
            uint3 corners = uint3(packed & 1023, (packed >> 10) & 1023, (packed >> 20) & 1023);
            work.Store3(indexAt, base + corners * vertexDwords);
        }
#endif
    }
#endif
}
