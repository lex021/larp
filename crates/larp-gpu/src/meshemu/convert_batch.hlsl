
StructuredBuffer<uint> src0 : register(t0);
StructuredBuffer<uint> src1 : register(t1);
StructuredBuffer<uint> src2 : register(t2);
StructuredBuffer<uint> src3 : register(t3);
StructuredBuffer<uint> jobs : register(t4);
RWStructuredBuffer<uint> dst : register(u0);
uint load(uint source, uint at) {
    if (source == 0) return src0[at];
    if (source == 1) return src1[at];
    if (source == 2) return src2[at];
    return src3[at];
}
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    uint count = jobs[0];
    if (id.x >= count) {
        return;
    }
    uint at = 4u + id.x * 4u;
    uint source = jobs[at];
    uint word = jobs[at + 1u];
    uint place = jobs[at + 2u];
    uint vertices = jobs[at + 3u];
    uint x = load(source, word);
    uint y = load(source, word + 1u);
    uint z = load(source, word + 2u);
    if (x > 65535u) {
        x = 0;
    }
    uint groups = x * min(y, 1u) * min(z, 1u);
    dst[place] = groups == 0 ? 0 : vertices;
    dst[place + 1u] = groups;
    dst[place + 2u] = 0;
    dst[place + 3u] = 0;
}
