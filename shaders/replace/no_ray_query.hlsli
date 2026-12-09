#ifndef LARP_NO_RAY_QUERY_INCLUDED
#define LARP_NO_RAY_QUERY_INCLUDED

// Model an empty acceleration structure, allowing the original miss and
// output paths to run without relying on data from an earlier dispatch.
struct NoRayQuery {
    void TraceRayInline(uint scene, uint flags, uint mask, RayDesc ray) {}
    bool Proceed() { return false; }
    void Abort() {}
    void CommitNonOpaqueTriangleHit() {}
    uint CandidateGeometryIndex() { return 0u; }
    uint CandidateInstanceContributionToHitGroupIndex() { return 0u; }
    uint CandidateInstanceID() { return 0u; }
    uint CandidatePrimitiveIndex() { return 0u; }
    uint CandidateType() { return 0u; }
    float2 CandidateTriangleBarycentrics() { return float2(0.0f, 0.0f); }
    bool CandidateTriangleFrontFace() { return false; }
    float CandidateTriangleRayT() { return 0.0f; }
    uint CommittedGeometryIndex() { return 0u; }
    uint CommittedInstanceContributionToHitGroupIndex() { return 0u; }
    uint CommittedInstanceIndex() { return 0u; }
    uint CommittedInstanceID() { return 0u; }
    float3x4 CommittedObjectToWorld3x4() {
        return float3x4(1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0);
    }
    uint CommittedPrimitiveIndex() { return 0u; }
    float CommittedRayT() { return 0.0f; }
    uint CommittedStatus() { return 0u; }
    float2 CommittedTriangleBarycentrics() { return float2(0.0f, 0.0f); }
    bool CommittedTriangleFrontFace() { return false; }
};

#endif
