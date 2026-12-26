# Included through CMAKE_PROJECT_INCLUDE, so the Cycles source stays untouched.
# The bridge is added after Cycles has defined all of its own targets.
if(NOT PROJECT_NAME STREQUAL "Cycles")
  return()
endif()
set(AR_BRIDGE_DIR "${CMAKE_CURRENT_LIST_DIR}" CACHE INTERNAL "")
cmake_language(DEFER DIRECTORY "${CMAKE_SOURCE_DIR}" CALL include "${AR_BRIDGE_DIR}/bridge.cmake")
