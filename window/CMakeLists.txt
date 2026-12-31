# 관리 창(C++ Qt Widgets). 열 때만 뜨고 닫으면 끝남. 사이트 관리는 늘 떠 있는 hsm 이 맡음
# 빌드: cmake -S window -B build/window -DCMAKE_PREFIX_PATH=~/Qt/6.12.1/macos && cmake --build build/window
cmake_minimum_required(VERSION 3.21)

# 버전은 지금처럼 hsm/__init__.py 한 곳에서 읽음
file(STRINGS "${CMAKE_CURRENT_SOURCE_DIR}/../hsm/__init__.py" _version REGEX "__version__ = ")
string(REGEX REPLACE ".*\"(.+)\".*" "\\1" HSM_VERSION "${_version}")

project(MallangSiteManagerWindow VERSION ${HSM_VERSION} LANGUAGES CXX)
set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_AUTOMOC ON)
set(CMAKE_AUTORCC ON)
if(MSVC)
    add_compile_options(/utf-8)  # 한글 글자를 그대로 씀
endif()

find_package(Qt6 6.12 REQUIRED COMPONENTS Widgets Network)

option(HSM_GRAB "화면 대조용 그림을 뜨는 도구(hsm-window-grab)도 만듦" OFF)
option(HSM_TESTS "자동 시험(ctest)도 만듦" OFF)

set(ASSETS "${CMAKE_CURRENT_SOURCE_DIR}/../hsm/assets")
# 확인 창의 예·아니요를 한글로 보이는 번역. 설치 폴더를 찾지 않게 실행 파일 안에 넣음
get_target_property(_qmake Qt6::qmake IMPORTED_LOCATION)
execute_process(COMMAND "${_qmake}" -query QT_INSTALL_TRANSLATIONS OUTPUT_VARIABLE QT_TRANSLATIONS OUTPUT_STRIP_TRAILING_WHITESPACE)
configure_file("${QT_TRANSLATIONS}/qtbase_ko.qm" "${CMAKE_CURRENT_BINARY_DIR}/qtbase_ko.qm" COPYONLY)
configure_file("${ASSETS}/icon.png" "${CMAKE_CURRENT_BINARY_DIR}/icon.png" COPYONLY)
file(WRITE "${CMAKE_CURRENT_BINARY_DIR}/window.qrc"
    "<RCC><qresource prefix=\"/\"><file>icon.png</file><file>qtbase_ko.qm</file></qresource></RCC>\n")

add_library(hsm_window_core STATIC
    src/common.cpp src/common.h
    src/backend.cpp src/backend.h
    src/theme.cpp src/theme.h
    src/single.cpp src/single.h
    src/gui.cpp src/gui.h
    src/gui_apache.cpp src/gui_apache.h
    src/gui_mcp.cpp src/gui_mcp.h
    src/gui_certs.cpp src/gui_certs.h
    src/credential.cpp src/credential.h
    src/feedback.cpp src/feedback.h
    src/gui_feedback.cpp src/gui_feedback.h
    src/qr.cpp src/qr.h
    third_party/qrcodegen/qrcodegen.cpp)
target_include_directories(hsm_window_core PUBLIC src third_party/qrcodegen)
target_compile_definitions(hsm_window_core PUBLIC HSM_VERSION="${HSM_VERSION}" QT_NO_KEYWORDS)
target_link_libraries(hsm_window_core PUBLIC Qt6::Widgets Qt6::Network)
# 운영체제의 자격 증명 저장소(credential.cpp)
if(APPLE)
    target_link_libraries(hsm_window_core PRIVATE "-framework CoreFoundation" "-framework Security")
elseif(WIN32)
    target_link_libraries(hsm_window_core PRIVATE advapi32)
endif()

set(NAME "mallang-site-manager")
qt_add_executable(hsm_window WIN32 MACOSX_BUNDLE src/main.cpp "${CMAKE_CURRENT_BINARY_DIR}/window.qrc")
set_target_properties(hsm_window PROPERTIES OUTPUT_NAME "${NAME}-window")
target_link_libraries(hsm_window PRIVATE hsm_window_core)

if(APPLE)
    set(MACOSX_BUNDLE_ICON_FILE icon.icns)
    set_source_files_properties("${ASSETS}/icon.icns" PROPERTIES MACOSX_PACKAGE_LOCATION Resources)
    target_sources(hsm_window PRIVATE "${ASSETS}/icon.icns")
    # Finder 와 메뉴에 보이는 한글 이름. 파일 이름은 NAME 그대로임
    foreach(_lang ko en)
        set(_strings "${CMAKE_CURRENT_BINARY_DIR}/${_lang}.lproj/InfoPlist.strings")
        configure_file(InfoPlist.strings "${_strings}" COPYONLY)
        set_source_files_properties("${_strings}" PROPERTIES MACOSX_PACKAGE_LOCATION "Resources/${_lang}.lproj")
        target_sources(hsm_window PRIVATE "${_strings}")
    endforeach()
    set_target_properties(hsm_window PROPERTIES
        MACOSX_BUNDLE_BUNDLE_NAME "${NAME}"
        # 알림 권한과 설정이 이어지게 바꾸지 않음
        MACOSX_BUNDLE_GUI_IDENTIFIER io.github.leekh4232.hossam-site-manager
        MACOSX_BUNDLE_BUNDLE_VERSION "${HSM_VERSION}"
        MACOSX_BUNDLE_SHORT_VERSION_STRING "${HSM_VERSION}"
        MACOSX_BUNDLE_INFO_PLIST "${CMAKE_CURRENT_SOURCE_DIR}/Info.plist.in")
elseif(WIN32)
    file(TO_CMAKE_PATH "${ASSETS}/icon.ico" _ico)
    file(WRITE "${CMAKE_CURRENT_BINARY_DIR}/icon.rc" "IDI_ICON1 ICON \"${_ico}\"\n")
    target_sources(hsm_window PRIVATE "${CMAKE_CURRENT_BINARY_DIR}/icon.rc")
endif()

if(HSM_GRAB)
    qt_add_executable(hsm_window_grab tools/grab.cpp "${CMAKE_CURRENT_BINARY_DIR}/window.qrc")
    set_target_properties(hsm_window_grab PROPERTIES OUTPUT_NAME hsm-window-grab)
    target_link_libraries(hsm_window_grab PRIVATE hsm_window_core)
    qt_add_executable(hsm_window_live tools/live.cpp)
    set_target_properties(hsm_window_live PROPERTIES OUTPUT_NAME hsm-window-live)
    target_link_libraries(hsm_window_live PRIVATE hsm_window_core)
    qt_add_executable(hsm_window_qrcheck tools/qrcheck.cpp)
    set_target_properties(hsm_window_qrcheck PROPERTIES OUTPUT_NAME hsm-window-qrcheck MACOSX_BUNDLE OFF)
    target_link_libraries(hsm_window_qrcheck PRIVATE hsm_window_core)
    qt_add_executable(hsm_window_routes tools/routes.cpp)
    set_target_properties(hsm_window_routes PROPERTIES OUTPUT_NAME hsm-window-routes MACOSX_BUNDLE OFF)
    target_link_libraries(hsm_window_routes PRIVATE hsm_window_core)
    qt_add_executable(hsm_window_closecheck tools/closecheck.cpp "${CMAKE_CURRENT_BINARY_DIR}/window.qrc")
    set_target_properties(hsm_window_closecheck PROPERTIES OUTPUT_NAME hsm-window-closecheck MACOSX_BUNDLE OFF)
    target_link_libraries(hsm_window_closecheck PRIVATE hsm_window_core)
endif()

if(HSM_TESTS)
    find_package(Qt6 6.12 REQUIRED COMPONENTS Test)
    enable_testing()
    qt_add_executable(hsm_window_tests tests/test_feedback.cpp)
    set_target_properties(hsm_window_tests PROPERTIES OUTPUT_NAME hsm-window-tests MACOSX_BUNDLE OFF)
    target_link_libraries(hsm_window_tests PRIVATE hsm_window_core Qt6::Test)
    add_test(NAME feedback COMMAND hsm_window_tests)
    qt_add_executable(hsm_single_tests tests/test_single.cpp)
    set_target_properties(hsm_single_tests PROPERTIES OUTPUT_NAME hsm-single-tests MACOSX_BUNDLE OFF)
    target_link_libraries(hsm_single_tests PRIVATE hsm_window_core Qt6::Test)
    add_test(NAME single COMMAND hsm_single_tests)
    qt_add_executable(hsm_window_ui_tests tests/test_window.cpp)
    set_target_properties(hsm_window_ui_tests PROPERTIES OUTPUT_NAME hsm-window-ui-tests MACOSX_BUNDLE OFF)
    target_link_libraries(hsm_window_ui_tests PRIVATE hsm_window_core Qt6::Test)
    add_test(NAME window COMMAND hsm_window_ui_tests)
    set_tests_properties(feedback single window PROPERTIES ENVIRONMENT "QT_QPA_PLATFORM=offscreen" TIMEOUT 60)
endif()
