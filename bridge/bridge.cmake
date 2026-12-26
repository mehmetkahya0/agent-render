# Reuse the exact flags and definitions of Cycles' src directory: class layouts depend on them.
set(_src "${CMAKE_SOURCE_DIR}/src")
get_directory_property(_defs DIRECTORY "${_src}" COMPILE_DEFINITIONS)
get_directory_property(_incs DIRECTORY "${_src}" INCLUDE_DIRECTORIES)
get_directory_property(_opts DIRECTORY "${_src}" COMPILE_OPTIONS)
get_directory_property(CMAKE_CXX_FLAGS DIRECTORY "${_src}" DEFINITION CMAKE_CXX_FLAGS)
get_target_property(_libs cycles LINK_LIBRARIES)

add_library(cycles_bridge SHARED
  "${AR_BRIDGE_DIR}/bridge.cpp" "${AR_BRIDGE_DIR}/bridge.h")
target_compile_definitions(cycles_bridge PRIVATE ${_defs} AR_BRIDGE_BUILD)
target_compile_options(cycles_bridge PRIVATE ${_opts})
target_include_directories(cycles_bridge PRIVATE "${_src}" ${_incs})
target_link_libraries(cycles_bridge PRIVATE ${_libs})
get_target_property(_std cycles CXX_STANDARD)
if(_std)
  set_target_properties(cycles_bridge PROPERTIES CXX_STANDARD ${_std})
endif()
set_target_properties(cycles_bridge PROPERTIES RUNTIME_OUTPUT_DIRECTORY "${CMAKE_BINARY_DIR}/bin")
# Turns crash offsets from the event log into function names.
target_link_options(cycles_bridge PRIVATE "/MAP:${CMAKE_BINARY_DIR}/bin/cycles_bridge.map")
