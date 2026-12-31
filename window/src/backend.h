// 관리자(hsm)와 주고받는 일을 모두 맡음. 창의 다른 곳은 hsm 을 직접 부르지 않음
//
// - 규격은 가지 leekh/hsm-rust-core 의 PORTING.md 「창이 hsm 에 요구할 규격」. 사이트 관리는 지금의 로컬 HTTP 규격 그대로임
// - 예전 창이 Python 모듈을 직접 부르던 일은 hsm 의 새 HTTP 경로로 부름. 창 쪽에서 더 정한 것은 window/NEEDS.md
// - 모든 함수는 기다리는 함수라 화면 스레드에서 부르지 않고 inBackground 로 부름(dataDir·hsmPath·frozen·mcpCommand 는 예외)
#pragma once

#include <QJsonArray>
#include <QJsonObject>
#include <QJsonValue>
#include <QString>
#include <QStringList>
#include <functional>
#include <optional>

// GitHub 의 새 릴리스(hsm/update.py 의 Release)
struct Release {
    QString version;
    QString notes;
    QString url;  // 이 운영체제용 첨부 파일. 없으면 빈 글자
    qint64 size = 0;
    QString sha256;
};

// MCP 를 등록할 프로그램(hsm/mcp_setup.py 의 Target)
struct McpTarget {
    QString key;    // claude | codex
    QString label;  // Claude Code | Codex
    QString exe;    // 없으면 설치되어 있지 않음
    std::optional<QStringList> current;  // 이미 등록된 명령(명령 + 인자)
    QString error;  // 등록 상태를 읽지 못한 까닭
};

// PHP 설정 항목 하나(php_schema 의 settings)
struct PhpField {
    QString name, label, fallback;
    bool flag;  // On|Off 로 켜고 끄는 항목
};

struct McpFound {
    std::optional<QStringList> command;  // 등록할 명령. 소스로 실행 중이면 없음
    QList<McpTarget> targets;
};

struct UpdateFound {
    std::optional<Release> release;
    QString target;  // 바꿀 대상. 바꿀 수 없으면 빈 글
};

// 내려받기 진행(update_job)
struct UpdateJob {
    bool running = false;
    int percent = 0;
    std::optional<bool> ok;
    QString error, path;
};

class Backend {
public:
    // 0.12.5 까지의 앱 폴더와 데이터 폴더를 지금 이름으로 옮김(rust/hsm/src/legacy.rs). 앱 폴더를 옮기느라 창이 닫혀야 하면 true
    static bool settle(bool stay);
    // 데이터 폴더. HSM_DATA_DIR 이 있으면 그것(시험)
    static QString dataDir();
    // hsm 실행 파일. HSM_EXE 가 있으면 그것(개발 중에는 Python 관리자를 부르는 스크립트), 없으면 창과 같은 폴더의 mallang-site-manager
    static QString hsmPath();
    // 설치한 앱으로 실행 중인지. 창 옆에 hsm 이 있으면 설치본으로 봄
    static bool frozen();

    // ---- 지금의 HTTP 규격(PORTING.md 「관리자 HTTP 규격」)
    // 관리자가 꺼져 있으면 ConnectionError, 관리자가 거절하면 HsmError. timeout 은 답을 기다릴 초
    static QJsonValue post(const QString &name, const QJsonObject &args = QJsonObject(), int timeout = 120);
    static bool isUp();
    static void startUp();   // hsm manager start
    static void shutDown();  // hsm manager stop

    // ---- 예전 창이 Python 모듈을 직접 부르던 일(PORTING.md 「직접 부르던 함수」)
    static bool autostartEnabled();     // autostart_state
    static void setAutostart(bool on);  // hsm autostart on|off
    static void openVscode(const QString &dir);                          // open_vscode
    static void openApp(const QString &app, const QString &dir);         // open_app. app: claude | chatgpt
    static void fixWithClaude(const QString &dir, const QString &id);    // open_claude. 터미널의 claude 에 고쳐 달라고 함
    static QJsonObject detect(const QString &path);  // detect. 이미 쓰는 이름은 hsm 이 앎
    static bool hostCheck(const QString &name);       // host_check
    static void hostAdd(const QStringList &names);    // host_add. 관리자 비밀번호를 묻는 동안 기다림
    static QList<PhpField> phpSchema();               // php_schema
    // 소스로 실행 중이면 없음. mcp_targets 가 답하기 전에 창에 먼저 보일 값
    static std::optional<QStringList> mcpCommand();
    static McpFound mcpTargets();  // mcp_targets. 로그인 셸을 읽느라 몇 초 걸림
    // mcp_register. 실패한 것만 「이름: 오류 한 줄」
    static QStringList mcpRegister(const QStringList &keys);
    static UpdateFound updateCheck(bool manual);  // update_check
    static void updateDownload(const QString &version);  // update_download
    static UpdateJob updateJob();                        // update_job
    static void updateCancel();                          // update_cancel
    static void updateInstall(const QString &path);      // update_install. 답한 뒤 관리자가 끝나므로 창도 곧바로 끝냄
    static void updateSkip(const QString &version);      // update_skip
    static QString notice();                             // notice. 사용자에게 알릴 글. 읽으면 지움
    static QString updateError();                        // update_error. 읽으면 지움
    static void trayShow();                              // tray_show. 내려간 트레이 아이콘을 다시 띄움
};
