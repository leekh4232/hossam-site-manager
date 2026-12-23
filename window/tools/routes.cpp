// 묶은 앱의 hsm 에 창의 Backend 로 새 HTTP 경로를 하나씩 불러 보고 「통과·실패」를 찍음
// 쓰는 법: HSM_EXE=<묶음>/Contents/MacOS/hsm HSM_DATA_DIR=<격리 데이터> hsm-window-routes <사이트 폴더>
// 컴퓨터를 바꾸는 경로(autostart 켜기, open_vscode·open_app·open_claude, host_add, mcp_register, update_download·install)는 부르지 않음
#include <QCoreApplication>
#include <QJsonArray>
#include <QJsonObject>

#include <cstdio>
#include <functional>

#include "backend.h"
#include "common.h"

int main(int argc, char *argv[]) {
    QCoreApplication app(argc, argv);
    const QString site = argc > 1 ? QString(argv[1]) : QString();
    int bad = 0;
    auto step = [&](const char *name, const std::function<QString()> &fn) {
        QString got;
        bool ok = true;
        try {
            got = fn();
        } catch (const std::exception &e) {
            ok = false;
            got = QString::fromUtf8(e.what());
        }
        if (got.startsWith("실패:")) {
            ok = false;
            got = got.mid(3).trimmed();
        }
        bad += !ok;
        std::printf("%s %s: %s\n", ok ? "통과" : "실패", name, got.toUtf8().constData());
        std::fflush(stdout);
    };
    step("manager start", [] {
        Backend::startUp();
        return QString(Backend::isUp() ? "켜짐" : "실패: 켜지지 않음");
    });
    step("list.autostart", [] {
        QJsonObject list = Backend::post("list").toObject();
        if (!list.contains("autostart"))
            return QString("실패: autostart 가 없음");
        return QStringLiteral("autostart=%1, version=%2").arg(list["autostart"].toBool()).arg(list["version"].toString());
    });
    step("autostart_state", [] { return QStringLiteral("enabled=%1").arg(Backend::autostartEnabled()); });
    step("tray_show", [] {
        Backend::trayShow();
        return QString("답함");
    });
    step("detect", [&] {
        QJsonObject d = Backend::detect(site);
        return QStringLiteral("kind=%1 name=%2").arg(d["kind"].toString(), d["name"].toString());
    });
    step("host_check", [] { return QStringLiteral("hsm-route-test.test → %1").arg(Backend::hostCheck("hsm-route-test.test")); });
    step("php_schema", [] {
        auto f = Backend::phpSchema();
        if (f.isEmpty())
            return QString("실패: 항목 없음");
        return QStringLiteral("%1개, 첫 항목 %2").arg(f.size()).arg(f[0].name);
    });
    step("mcp_targets", [] {
        McpFound m = Backend::mcpTargets();
        QStringList parts;
        parts << (m.command ? m.command->join(' ') : QString("명령 없음"));
        for (const McpTarget &t : m.targets)
            parts << QStringLiteral("%1(%2)").arg(t.label, t.exe.isEmpty() ? "없음" : "있음");
        return parts.join(", ");
    });
    step("update_check", [] {
        UpdateFound u = Backend::updateCheck(true);
        return QStringLiteral("release=%1 target=%2").arg(u.release ? u.release->version : "없음", u.target.isEmpty() ? "없음" : u.target);
    });
    step("update_job", [] {
        UpdateJob j = Backend::updateJob();
        return QStringLiteral("running=%1 percent=%2").arg(j.running).arg(j.percent);
    });
    step("update_cancel", [] {
        Backend::updateCancel();
        return QString("답함");
    });
    step("update_error", [] { return QStringLiteral("「%1」").arg(Backend::updateError()); });
    step("manager stop", [] {
        Backend::shutDown();
        return QString(Backend::isUp() ? "실패: 아직 켜져 있음" : "꺼짐");
    });
    std::printf("실패 %d개\n", bad);
    return bad ? 1 : 0;
}
