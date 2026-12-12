
cbuffer Layout : register(b0) {
    uint first_word;
    uint stride_words;
    uint count_word;
    uint maximum;
    uint vertices;
    uint has_counter;
};
ByteAddressBuffer args : register(t0);
StructuredBuffer<uint> counter : register(t1);
RWStructuredBuffer<uint> output_args : register(u0);

[numthreads(64, 1, 1)]
void main(uint id : SV_DispatchThreadID) {
    uint active = maximum;
    [branch] if (has_counter != 0) {
        active = min(active, counter[count_word]);
    }
    if (id >= active) {
        return;
    }
    uint at = (first_word + id * stride_words) * 4u;
    uint3 dispatch = args.Load3(at);
    uint groups = dispatch.x <= 65535u && dispatch.y != 0 && dispatch.z != 0 ? dispatch.x : 0;
    uint out_word = id * 4u;
    output_args[out_word] = groups != 0 ? vertices : 0;
    output_args[out_word + 1u] = groups;
    output_args[out_word + 2u] = 0;
    output_args[out_word + 3u] = 0;
}
