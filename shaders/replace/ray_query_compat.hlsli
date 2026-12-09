#ifndef LARP_RAY_QUERY_COMPAT_INCLUDED
#define LARP_RAY_QUERY_COMPAT_INCLUDED

#ifdef LARP_NO_RT_SHADOWS
#include "no_ray_query.hlsli"
#define LARP_RAY_QUERY(flags) NoRayQuery
#define LARP_RAY_SCENE(name, slot) static const uint name = 0u
#else
#define LARP_RAY_QUERY(flags) RayQuery<flags>
#define LARP_RAY_SCENE(name, slot) RaytracingAccelerationStructure name : register(slot, space1)
#endif

#endif
