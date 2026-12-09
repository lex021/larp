#ifndef LARP_VIEW_HEAP_LAYOUT_INCLUDED
#define LARP_VIEW_HEAP_LAYOUT_INCLUDED

// The build supplies the descriptor count for each installed variant.
// Match descriptor::host::title_end and its reserved single and staged regions.
#ifndef LARP_VIEW_HEAP_SIZE
#define LARP_VIEW_HEAP_SIZE 1000000u
#endif
static const uint NULL_SLOT = LARP_VIEW_HEAP_SIZE - 1u;
static const uint TITLE_LIMIT = NULL_SLOT - 1u - (1u << 17u) - (1u << 18u);
static const uint HEAP_VIEW_SLOT = TITLE_LIMIT + 1u;

// Keep in step with larp_shader::emit's VIEW_REMAP_BASE and VIEW_REMAP_COUNT.
uint title_view_slot(uint guest, ByteAddressBuffer shifts)
{
#if LARP_VIEW_HEAP_SIZE == 1000000u
    const uint remap_base = 1000000u;
    const uint remap_count = (1u << 21u) - remap_base;
    if (guest >= TITLE_LIMIT)
    {
        uint row = remap_base + min(guest - TITLE_LIMIT, remap_count - 1u);
        uint physical = shifts.Load(row * 4u);
        return physical != 0u ? physical : TITLE_LIMIT;
    }
    return guest;
#else
    return min(guest, TITLE_LIMIT);
#endif
}

#endif
