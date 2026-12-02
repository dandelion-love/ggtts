/* Link test fixture to local Rust trial adapter without replacing either source. */
#define ggtts_pcm_free fixture_pcm_free
#include "boundary_reader_fixture.c"
#undef ggtts_pcm_free
