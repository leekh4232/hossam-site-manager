#include "backend.h"

#include "common.h"

#include <QCoreApplication>
#include <QDir>
#include <QElapsedTimer>
#include <QFile>
#include <QFileInfo>
#include <QJsonDocument>
#include <QProcess>
#include <QStandardPaths>
#include <QTcpSocket>
#include <QThread>
#include <cstdio>

#ifdef Q_OS_WIN
#define NOMINMAX
#include <windows.h>
#endif

namespace {
QJsonObject readJson(const QString &path) {
    QFile f(path);
    if (!f.open(QIODevice::ReadOnly))
        return {};
    QByteArray text = f.readAll();
    if (text.startsWith("\xEF\xBB\xBF"))  // 윈도우 메모장이 붙이기도 함
        text.remove(0, 3);
    return QJsonDocument::fromJson(text).object();
}

// 관리자(util.rs 의 parse_config)와 같은 번호를 골라야 함
int port() {
#ifdef Q_OS_WIN
    const double max = 65534;
#else
    const double max = 65535;
#endif
    double p = readJson(Backend::dataDir() + "/config.json").value("port").toDouble();
    return p >= 1 && p <= max && p == int(p) ? int(p) : 4480;
}

QString firstLine(const QString &text) {
    for (const QString &line : text.split('\n')) {
        if (!line.trimmed().isEmpty())
            return line.trimmed();
    }
    return QStringLiteral("알 수 없는 오류");
}

// 최상위 객체에서 key 객체의 이름들을 적힌 차례대로. QJsonObject 는 이름 순으로 늘어놓아 환경 변수의 차례를 잃음
QStringList keysInOrder(const QByteArray &raw, const QString &key) {
    QStringList out;
    int depth = 0, i = 0;
    bool inside = false, expectKey = false;
    auto readString = [&raw, &i]() {
        QByteArray s;
        for (++i; i < raw.size() && raw[i] != '"'; ++i) {
            if (raw[i] == '\\')
                s += raw[i++];
            s += raw[i];
        }
        ++i;
        return QJsonDocument::fromJson("[\"" + s + "\"]").array().at(0).toString();
    };
    while (i < raw.size()) {
        char c = raw[i];
        if (c == '"') {
            QString s = readString();
            int j = i;
            while (j < raw.size() && QChar(raw[j]).isSpace())
                ++j;
            bool isKey = j < raw.size() && raw[j] == ':';
            if (isKey && inside && depth == 2)
                out << s;
            if (isKey && depth == 1 && s == key) {
                ++j;
                while (j < raw.size() && QChar(raw[j]).isSpace())
                    ++j;
                expectKey = j < raw.size() && raw[j] == '{';
            }
            continue;
        }
        if (c == '{' || c == '[') {
            ++depth;
            if (expectKey && depth == 2 && c == '{') {
                inside = true;
                expectKey = false;
            }
        } else if (c == '}' || c == ']') {
            if (inside && depth == 2)
                return out;
            --depth;
        }
        ++i;
    }
    return out;
}

// hsm 을 명령으로 부름. 실패하면 표준 오류의 글. 돌려주는 값은 종료 코드(0 이나 expected)
int runHsm(const QStringList &args, int expected = 0) {
    QProcess p;
    p.setProgram(Backend::hsmPath());
    p.setArguments(args);
    p.setWorkingDirectory(QDir::tempPath());
#ifdef Q_OS_WIN
    // hsm.exe 는 콘솔용이라 그냥 띄우면 검은 창이 잠깐 뜸
    p.setCreateProcessArgumentsModifier([](QProcess::CreateProcessArguments *a) { a->flags |= CREATE_NO_WINDOW; });
#endif
    p.start();
    if (!p.waitForStarted())
        throw HsmError(QStringLiteral("관리자를 실행하지 못함: %1").arg(QDir::toNativeSeparators(Backend::hsmPath())));
    p.waitForFinished(-1);
    if (p.exitStatus() != QProcess::NormalExit || (p.exitCode() != 0 && p.exitCode() != expected)) {
        QString err = QString::fromUtf8(p.readAllStandardError()).trimmed();
        throw HsmError(err.isEmpty() ? firstLine(QString::fromUtf8(p.readAllStandardOutput())) : err);
    }
    return p.exitCode();
}

void until(const std::function<bool()> &ok, int seconds, const QString &message) {
    QElapsedTimer t;
    t.start();
    while (!ok()) {
        if (t.elapsed() > seconds * 1000)
            throw HsmError(message);
        QThread::msleep(200);
    }
}

QStringList strings(const QJsonValue &v) {
    QStringList out;
    for (const QJsonValue &x : v.toArray())
        out << x.toString();
    return out;
}
}

// 0.12.5 까지의 데이터 폴더 이름
static const QString OLD_DATA = QStringLiteral("hossam-site-manager");

bool Backend::settle(bool stay) {
    if (!frozen())
        return false;
    try {
        // 윈도우는 옮기지 않아 늘 0 을 돌려줌
        if (!stay && QCoreApplication::applicationDirPath().contains("Hossam Site Manager")
            && runHsm({"__relocate", QString::number(QCoreApplication::applicationPid())}, 3) == 3)
            return true;
        if (QDir(dataDir()).dirName() == OLD_DATA)
            runHsm({"__migrate"});
    } catch (const HsmError &e) {
        std::fprintf(stderr, "%s\n", e.what());  // 지금 자리에서 그대로 씀
    }
    return false;
}

QString Backend::dataDir() {
    QString given = qEnvironmentVariable("HSM_DATA_DIR");
    if (!given.isEmpty())
        return QDir::cleanPath(given);
#ifdef Q_OS_WIN
    QString base = qEnvironmentVariable("APPDATA");
    if (base.isEmpty())
        base = QDir::homePath() + "/AppData/Roaming";
#else
    QString base = QDir::homePath() + "/Library/Application Support";
#endif
    // 옛 폴더를 옮기지 못했으면 그대로 씀(rust/hsm/src/util.rs 의 data 와 같은 기준)
    const QString now = QDir::cleanPath(base + "/mallang-site-manager"), old = QDir::cleanPath(base + "/" + OLD_DATA);
    return !QFileInfo::exists(now) && QFileInfo(old).isDir() ? old : now;
}

QString Backend::hsmPath() {
    QString given = qEnvironmentVariable("HSM_EXE");
    if (!given.isEmpty())
        return given;
#ifdef Q_OS_WIN
    return QCoreApplication::applicationDirPath() + "/mallang-site-manager.exe";
#else
    return QCoreApplication::applicationDirPath() + "/mallang-site-manager";
#endif
}

bool Backend::frozen() {
    return qEnvironmentVariable("HSM_EXE").isEmpty() && QFileInfo(hsmPath()).isExecutable();
}

namespace {
// 관리자를 부른 토큰이 틀림
struct Unauthorized {};

QJsonValue postOnce(const QString &name, const QJsonObject &args, int timeout) {
    QFile tokenFile(Backend::dataDir() + "/token");
    // 깨진 토큰의 줄바꿈이 머리글을 끊지 않게 첫 줄만 씀
    QByteArray token = tokenFile.open(QIODevice::ReadOnly) ? tokenFile.readLine().trimmed() : QByteArray();
    QTcpSocket sock;
    sock.connectToHost(QStringLiteral("127.0.0.1"), port());
    // 방화벽 설정에 따라 닫힌 포트가 거절 대신 시간 초과로 끝나기도 함. 둘 다 꺼진 것으로 봄
    if (!sock.waitForConnected(5000))
        throw ConnectionError(sock.error() == QAbstractSocket::SocketTimeoutError ? QStringLiteral("관리자가 응답하지 않음")
                                                                                  : sock.errorString());
    QByteArray body = QJsonDocument(args).toJson(QJsonDocument::Compact);
    QByteArray req = "POST /" + name.toUtf8() + " HTTP/1.1\r\nHost: 127.0.0.1:" + QByteArray::number(port()) +
                     "\r\nAuthorization: Bearer " + token + "\r\nContent-Type: application/json\r\nContent-Length: " +
                     QByteArray::number(body.size()) + "\r\nConnection: close\r\n\r\n" + body;
    sock.write(req);
    // 관리자는 답을 보낸 뒤 연결을 끊음
    QByteArray raw;
    QElapsedTimer t;
    t.start();
    const qint64 limit = qint64(timeout) * 1000;
    bool ended = false;
    qint64 size = 0;
    while (!ended && t.elapsed() < limit) {
        if (sock.bytesAvailable())
            raw += sock.readAll();
        int end = raw.indexOf("\r\n\r\n");
        if (end >= 0) {
            QByteArray head = raw.left(end).toLower();
            int at = head.indexOf("content-length:");
            if (at >= 0) {
                int lineEnd = head.indexOf("\r\n", at);
                size = head.mid(at + 15, (lineEnd < 0 ? head.size() : lineEnd) - at - 15).trimmed().toLongLong();
                ended = raw.size() - end - 4 >= size;
            }
        }
        if (sock.state() != QAbstractSocket::ConnectedState && !sock.bytesAvailable())
            ended = true;
        if (!ended)
            sock.waitForReadyRead(int(qMax<qint64>(1, qMin<qint64>(limit - t.elapsed(), 1000))));
    }
    if (!ended)  // 꺼진 것이 아니라 오래 걸리는 것임. 꺼졌다고 하면 다시 켜거나 거듭 누르게 됨
        throw HsmError(QStringLiteral("관리자가 %1초 안에 답하지 않았습니다. 하던 일은 계속되고 있을 수 있으니 잠시 뒤 상태를 다시 확인해 주세요.").arg(timeout));
    raw += sock.readAll();
    int end = raw.indexOf("\r\n\r\n");
    if (end < 0 || !raw.startsWith("HTTP/"))
        throw ConnectionError(QStringLiteral("관리자가 답하지 않고 연결을 끊음"));
    int status = raw.mid(raw.indexOf(' ') + 1, 3).toInt();
    QByteArray payload = raw.mid(end + 4);
    if (payload.size() < size)  // 관리자가 끝나면서 끊김
        throw ConnectionError(QStringLiteral("관리자의 답이 도중에 끊김"));
    QJsonParseError error;
    QJsonDocument doc = QJsonDocument::fromJson(payload, &error);
    if (error.error != QJsonParseError::NoError)
        throw HsmError(QStringLiteral("포트 %1 를 다른 프로그램이 쓰고 있음").arg(port()));
    QJsonValue value = doc.isArray() ? QJsonValue(doc.array()) : QJsonValue(doc.object());
    if (status == 401)
        throw Unauthorized();
    if (status != 200)
        throw HsmError(doc.object().value("error").toString());
    if (name == "get" && value.isObject()) {
        QJsonObject o = value.toObject();
        o.insert("_varsOrder", QJsonArray::fromStringList(keysInOrder(payload, "vars")));
        value = o;
    }
    return value;
}
}

QJsonValue Backend::post(const QString &name, const QJsonObject &args, int timeout) {
    // 토큰 파일이 깨져 있었으면 첫 요청 뒤에 관리자가 되돌려 둠
    for (int i = 0; i < 2; ++i) {
        try {
            return postOnce(name, args, timeout);
        } catch (const Unauthorized &) {
        }
    }
    throw HsmError(QStringLiteral("포트 %1 을(를) 다른 사용자나 다른 데이터 폴더의 관리자가 쓰고 있습니다. %2 에 {\"port\": %3} 처럼 다른 포트를 적고 앱을 다시 열어 주세요.")
                       .arg(port()).arg(QDir::toNativeSeparators(dataDir() + "/config.json")).arg(port() < 65000 ? port() + 10 : 4480));
}

bool Backend::isUp() {
    try {
        post("ping");
        return true;
    } catch (const ConnectionError &) {
        return false;
    } catch (const HsmError &e) {
        // ping 을 모르는 0.12.2 까지의 관리자가 떠 있음(업데이트 직후)
        if (QString::fromUtf8(e.what()).startsWith(QStringLiteral("없는 명령")))
            return true;
        throw;
    }
}

void Backend::startUp() {
    // 자동 시작이 켜져 있으면 그것으로, 아니면 따로 띄움. hsm manager start 는 뜰 때까지 기다림
    if (isUp())
        return;
    runHsm({"manager", "start"});
    until([] {
        try {
            return isUp();
        } catch (const HsmError &) {
            return false;  // 첫 실행이라 토큰을 아직 만드는 중
        }
    }, 20, QStringLiteral("관리자가 뜨지 않음. %1 를 확인").arg(QDir::toNativeSeparators(dataDir() + "/logs/manager.log")));
}

void Backend::shutDown() {
    runHsm({"manager", "stop"});
}

bool Backend::autostartEnabled() {
    return post("autostart_state").toObject().value("enabled").toBool();
}

void Backend::setAutostart(bool on) {
    // 관리자를 껐다 켜므로 관리자에게 묻지 않고 명령으로 부름
    runHsm({"autostart", on ? "on" : "off"});
}

void Backend::openVscode(const QString &dir) {
    post("open_vscode", {{"dir", dir}});
}

void Backend::openApp(const QString &app, const QString &dir) {
    post("open_app", {{"app", app}, {"dir", dir}});
}

void Backend::fixWithClaude(const QString &dir, const QString &id) {
    post("open_claude", {{"dir", dir}, {"id", id}});
}

QJsonObject Backend::detect(const QString &path) {
    return post("detect", {{"path", path}}).toObject();
}

bool Backend::hostCheck(const QString &name) {
    return post("host_check", {{"name", name}}).toObject().value("opens").toBool();
}

void Backend::hostAdd(const QStringList &names) {
    post("host_add", {{"names", QJsonArray::fromStringList(names)}}, 190);
}

QList<PhpField> Backend::phpSchema() {
    QJsonObject o = post("php_schema").toObject();
    QString flag = o["flag"].toString();
    QList<PhpField> out;
    for (const QJsonValue &v : o["settings"].toArray()) {
        QJsonObject s = v.toObject();
        out << PhpField{s["name"].toString(), s["label"].toString(), s["default"].toString(), s["pattern"].toString() == flag};
    }
    return out;
}

std::optional<QStringList> Backend::mcpCommand() {
    if (!frozen())
        return std::nullopt;
    return QStringList{QDir::toNativeSeparators(hsmPath()), "mcp"};
}

McpFound Backend::mcpTargets() {
    QJsonObject o = post("mcp_targets").toObject();
    McpFound found;
    if (o["command"].isArray())
        found.command = strings(o["command"]);
    for (const QJsonValue &v : o["targets"].toArray()) {
        QJsonObject x = v.toObject();
        McpTarget t{x["key"].toString(), x["label"].toString(), x["exe"].toString(), std::nullopt, x["error"].toString()};
        if (x["current"].isArray())
            t.current = strings(x["current"]);
        found.targets << t;
    }
    return found;
}

QStringList Backend::mcpRegister(const QStringList &keys) {
    return strings(post("mcp_register", {{"keys", QJsonArray::fromStringList(keys)}}).toObject().value("errors"));
}

UpdateFound Backend::updateCheck(bool manual) {
    QJsonObject o = post("update_check", {{"manual", manual}}).toObject();
    UpdateFound found;
    if (o["release"].isObject()) {
        QJsonObject r = o["release"].toObject();
        found.release = Release{r["version"].toString(), r["notes"].toString(), r["url"].toString(), qint64(r["size"].toDouble()),
                                r["sha256"].toString()};
    }
    found.target = o["target"].toString();
    return found;
}

void Backend::updateDownload(const QString &version) {
    post("update_download", {{"version", version}});
}

UpdateJob Backend::updateJob() {
    QJsonObject o = post("update_job").toObject();
    UpdateJob j;
    j.running = o["running"].toBool();
    j.percent = o["percent"].toInt();
    if (o["ok"].isBool())
        j.ok = o["ok"].toBool();
    j.error = o["error"].toString();
    j.path = o["path"].toString();
    return j;
}

void Backend::updateCancel() {
    post("update_cancel");
}

void Backend::updateInstall(const QString &path) {
    post("update_install", {{"path", path}, {"pid", double(QCoreApplication::applicationPid())}});
}

void Backend::updateSkip(const QString &version) {
    post("update_skip", {{"version", version}});
}

QString Backend::notice() {
    return post("notice").toObject().value("text").toString();
}

QString Backend::updateError() {
    return post("update_error").toObject().value("error").toString();
}

void Backend::trayShow() {
    post("tray_show");
}
