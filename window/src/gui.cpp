#include "gui.h"

#include "gui_apache.h"
#include "gui_certs.h"
#include "gui_feedback.h"
#include "gui_mcp.h"
#include "qr.h"

#include <QApplication>
#include <QCheckBox>
#include <QComboBox>
#include <QDesktopServices>
#include <QDragEnterEvent>
#include <QDropEvent>
#include <QFileInfo>
#include <QFontDatabase>
#include <QGridLayout>
#include <QImage>
#include <QMenuBar>
#include <QMessageBox>
#include <QMimeData>
#include <QPalette>
#include <QPlainTextEdit>
#include <QProgressBar>
#include <QScrollArea>
#include <QScrollBar>
#include <QShortcut>
#include <QTextBrowser>
#include <QTextBlock>
#include <QTextCursor>
#include <QTextDocument>
#include <QTimer>
#include <QUrl>

const QList<QPair<QString, QString>> KINDS = {
    {"static", "정적(HTML)"}, {"flask", "Flask"}, {"express", "Express"}, {"hono", "Hono"}, {"php", "PHP"}};

QString kindName(const QString &kind) {
    for (const auto &k : KINDS) {
        if (k.first == kind)
            return k.second;
    }
    return kind;
}

QPair<QString, QString> stateOf(const QString &state) {
    static const QHash<QString, QPair<QString, QString>> states = {
        {"running", {"실행 중", GREEN}}, {"stopped", {"중지됨", GRAY}}, {"starting", {"시작 중", ORANGE}},
        {"installing", {"패키지 설치 중", ORANGE}}, {"error", {"문제 있음", RED}}};
    return states.value(state, {state, GRAY});
}

namespace {
QJsonValue textValue(QLineEdit *w) {
    QString t = w->text().trimmed();
    return t.isEmpty() ? QJsonValue() : QJsonValue(t);
}

QJsonValue numberValue(QLineEdit *w) {
    return w->text().trimmed().isEmpty() ? QJsonValue() : QJsonValue(w->text().trimmed().toInt());
}

QJsonObject obj(const QJsonValue &v) {
    return v.isObject() ? v.toObject() : QJsonObject();
}
}

// ---- 사이트 추가·설정

EditDialog::EditDialog(QWidget *parent, const std::optional<QJsonObject> &site, const QJsonObject &preset)
    : Form(parent), site(site) {
    QJsonObject s = site ? *site : preset;
    setWindowTitle(site ? QStringLiteral("%1 설정").arg(s["id"].toString()) : QStringLiteral("사이트 추가"));
    form = new QVBoxLayout;
    form->setContentsMargins(24, 20, 24, 8);
    form->setSpacing(12);

    id = text(s.value("id"), "my-site");
    kind = new QComboBox;
    for (const auto &k : KINDS)
        kind->addItem(k.second, k.first);
    kind->setCurrentIndex(qMax(kind->findData(s.value("kind").toString()), 0));
    connect(kind, &QComboBox::currentIndexChanged, this, [this] { sync(); });
    if (!site)
        pair({field("이름", id, "영문 소문자·숫자·- 로 2~32자"), field("종류", kind)});
    dir = text(s.value("dir"));
    form->addWidget(field("사이트 폴더", picker(dir, true)));
    root = text(s.value("root"), "public");
    entry = text(s.value("entry"));
    port = number(s.value("port"), site ? "" : "자동");
    rootField = field("공개 폴더", root, "사이트 폴더 안의 폴더. 폴더 전체는 .");
    entryField = field("진입점", entry, " ");
    pair({rootField, entryField, field("포트", port, site ? "" : "비우면 빈 포트를 고름")});

    lan = new QCheckBox("다른 기기 접속(같은 네트워크의 휴대폰과 컴퓨터에서도 열림)");
    lan->setChecked(truthy(s.value("lan")));
    form->addWidget(lan);
    reload = new QCheckBox("저장하면 자동 재시작(코드 파일을 저장할 때마다 다시 시작함)");
    reload->setChecked(truthy(s.value("reload")));
    form->addWidget(reload);

    useAuth = new QCheckBox("비밀번호 보호");
    useAuth->setChecked(truthy(s.value("authUser")));
    form->addWidget(useAuth);
    user = text(s.value("authUser"));
    password = text();
    password->setEchoMode(QLineEdit::Password);
    toggled(useAuth, {pair({field("사용자 이름", user, " "),
                            field("비밀번호", password, truthy(s.value("authUser")) ? "비우면 그대로 둠" : " ")})});

    QJsonObject tls = obj(s.value("tls")), ca = obj(s.value("ca"));
    useTls = new QCheckBox("HTTPS");
    useTls->setChecked(!tls.isEmpty());
    form->addWidget(useTls);
    cert = text(tls.value("cert"));
    key = text(tls.value("key"));
    caCert = text(ca.value("cert"));
    caPort = number(ca.value("port"));
    issued = new QComboBox;
    issued->setSizeAdjustPolicy(QComboBox::AdjustToMinimumContentsLengthWithIcon);
    issued->addItem("파일을 직접 고름");
    QList<QWidget *> fields = {field("발급한 인증서", issued, "고르면 아래의 인증서, 키, CA 인증서를 채움"), field("인증서 파일", picker(cert)), field("키 파일", picker(key)),
                               field("휴대폰에 설치할 CA 인증서(선택)", picker(caCert)), field("CA 내려받기 포트", caPort, "비우면 빈 포트를 고름")};
    for (QWidget *w : fields)
        form->addWidget(w);
    toggled(useTls, fields);
    inBackground(this, [] { return Backend::post("certs").toObject()["certs"].toArray(); },
                 [this](const QJsonArray &found) { showIssued(found); }, [](const QString &) {});

    more = new QCheckBox("고급 설정 보기");
    form->addWidget(more);
    dataDir = text(s.value("dataDir"), "data");
    QStringList lines;
    QJsonObject vs = obj(s.value("vars"));
    QStringList order;
    for (const QJsonValue &k : s.value("_varsOrder").toArray())
        order << k.toString();
    for (const QString &k : vs.keys()) {
        if (!order.contains(k))
            order << k;
    }
    for (const QString &k : order)
        lines << k + "=" + str(vs.value(k));
    vars = new QPlainTextEdit(lines.join("\n"));
    vars->setPlaceholderText("이름=값");
    vars->setFixedHeight(90);
    body = number(s.value("maxBodyMB"), "5");
    concurrent = number(s.value("maxConcurrent"), "50");
    appFields = {field("데이터 폴더", dataDir, "앱이 파일을 저장할 사이트 폴더 안의 폴더. DATA_DIR 로 넘김"),
                 field("환경 변수", vars, "한 줄에 하나씩")};
    for (QWidget *w : appFields)
        form->addWidget(w);
    concurrentField = field("동시 요청 제한", concurrent);
    limits = pair({field("요청 크기 제한(MB)", body), concurrentField});
    connect(more, &QCheckBox::toggled, this, [this] { sync(); });

    fail = colored("", RED);
    form->addWidget(fail);
    form->addStretch();

    remove = button("등록 삭제", [this] { doRemove(); }, "danger");
    remove->setVisible(bool(site));
    save = button("저장", [this] { doSave(); }, "primary");
    save->setDefault(true);
    QHBoxLayout *foot = row({remove, button("취소", [this] { reject(); }), save}, 1);
    foot->setContentsMargins(24, 8, 24, 18);

    scroll = scrolled(form);
    auto *lay = new QVBoxLayout(this);
    lay->setContentsMargins(0, 0, 0, 0);
    lay->addWidget(scroll);
    lay->addLayout(foot);
    sync();
    resize(620, 600);
    // 발급한 인증서 목록은 나중에 채워지고, 고르면 아래 칸들이 바뀜
    for (QWidget *w : {static_cast<QWidget *>(issued), static_cast<QWidget *>(more)})
        w->setProperty(NOT_INPUT, true);
    watchChanges();
}

void EditDialog::sync() {
    QString k = kind->currentData().toString();
    bool isMore = more->isChecked();
    bool app = k == "flask" || k == "express" || k == "hono";
    rootField->setVisible(!app);
    entryField->setVisible(app);
    reload->setVisible(app);
    QString sample = "wsgi:app", hint = "모듈:속성 형식";
    if (k == "express") {
        sample = "server.js";
        hint = "앱은 환경 변수 HOST 와 PORT 로 열어야 함";
    } else if (k == "hono") {
        sample = "dist/index.js";
        hint = "앱은 환경 변수 HOST 와 PORT 로 열어야 함. TypeScript 는 빌드한 .js 를 고름(Node 22.18 이상이면 .ts 도 됨)";
    }
    entry->setPlaceholderText(sample);
    entryField->note->setText(hint);
    appFields[0]->setVisible(app && isMore);
    appFields[1]->setVisible(k != "static" && isMore);
    limits->setVisible(isMore);
    concurrentField->setVisible(k != "static");
}

void EditDialog::showIssued(const QJsonArray &certs) {
    for (const QJsonValue &c : certs) {
        if (!c["problem"].isString())
            issued->addItem(certLine(c.toObject()), c.toObject());
    }
    // 적힌 경로가 발급한 인증서면 그것을 고른 것으로 보임
    auto match = [this] {
        int at = 0;
        for (int i = 1; i < issued->count(); ++i) {
            if (issued->itemData(i).toJsonObject()["cert"].toString() == cert->text().trimmed())
                at = i;
        }
        issued->setCurrentIndex(at);
    };
    match();
    connect(cert, &QLineEdit::textChanged, this, match);
    connect(issued, &QComboBox::activated, this, [this](int i) {
        if (i == 0)
            return;
        QJsonObject c = issued->itemData(i).toJsonObject();
        cert->setText(c["cert"].toString());
        key->setText(c["key"].toString());
        caCert->setText(c["ca"].toString());
    });
}

QJsonObject EditDialog::values() {
    QJsonObject out{{"id", id->text().trimmed()}, {"dir", dir->text().trimmed()}, {"port", numberValue(port)}, {"lan", lan->isChecked()},
                    {"maxBodyMB", numberValue(body)}, {"auth", QJsonValue()}, {"tls", QJsonValue()}, {"ca", QJsonValue()}};
    QString k = kind->currentData().toString();
    if (k == "static" || k == "php") {
        out["root"] = textValue(root);
    } else {
        out["entry"] = textValue(entry);
        out["dataDir"] = textValue(dataDir);
        out["reload"] = reload->isChecked();
    }
    if (k != "static") {
        QJsonObject merged;
        if (site) {
            for (const QString &name : obj(site->value("vars")).keys())
                merged[name] = QJsonValue();
        }
        for (const QString &line : vars->toPlainText().split('\n')) {
            if (line.trimmed().isEmpty())
                continue;
            int eq = line.indexOf('=');
            QString name = eq < 0 ? line : line.left(eq);
            if (eq < 0 || name.trimmed().isEmpty())
                throw HsmError(QStringLiteral("환경 변수는 이름=값 형식: %1").arg(line));
            merged[name.trimmed()] = line.mid(eq + 1).trimmed();
        }
        out["maxConcurrent"] = numberValue(concurrent);
        out["vars"] = merged;
    }
    if (useAuth->isChecked())
        out["auth"] = QJsonObject{{"user", user->text().trimmed()}, {"password", password->text()}};
    if (useTls->isChecked()) {
        out["tls"] = QJsonObject{{"cert", cert->text().trimmed()}, {"key", key->text().trimmed()}};
        if (!caCert->text().trimmed().isEmpty())
            out["ca"] = QJsonObject{{"cert", caCert->text().trimmed()}, {"port", numberValue(caPort)}};
    }
    if (!site)
        out["kind"] = k;
    return out;
}

void EditDialog::failed(const QString &message) {
    save->setEnabled(true);
    save->setText("저장");
    fail->setText(message);
    QTimer::singleShot(0, this, [this] { scroll->ensureWidgetVisible(fail); });
}

void EditDialog::doSave() {
    QJsonObject v;
    try {
        v = values();
    } catch (const HsmError &e) {
        return failed(QString::fromUtf8(e.what()));
    }
    save->setEnabled(false);
    save->setText("저장 중");
    QString name = site ? "update" : "add";
    inBackground(this, [name, v] { return Backend::post(name, v); }, [this](const QJsonValue &) { accept(); },
                 [this](const QString &m) { failed(m); });
}

void EditDialog::doRemove() {
    QString name = (*site)["id"].toString();
    auto ask = QMessageBox::question(this, "등록 삭제", QStringLiteral("%1 의 등록과 로그를 지울까요?\n사이트 폴더는 그대로 둡니다.").arg(name));
    if (ask == QMessageBox::Yes)
        inBackground(this, [name] { return Backend::post("remove", {{"id", name}}); }, [this](const QJsonValue &) { accept(); },
                     [this](const QString &m) { failed(m); });
}

// ---- 로그, 공유, 업데이트

LogDialog::LogDialog(QWidget *parent, const QJsonObject &site) : QDialog(parent), site(site) {
    setWindowTitle(QStringLiteral("%1 로그").arg(site["id"].toString()));
    resize(900, 560);
    kind = new QComboBox;
    if (site["kind"].toString() != "static")
        kind->addItem(site["kind"].toString() == "php" ? "PHP 오류 기록" : "앱 로그", "app");
    kind->addItem("접속 기록", "access");
    connect(kind, &QComboBox::currentIndexChanged, this, [this] { switchKind(); });
    word = new QLineEdit;
    word->setPlaceholderText("찾기");
    word->setAccessibleName("찾기");
    word->setFixedWidth(220);
    connect(word, &QLineEdit::returnPressed, this, [this] { findWord(); });
    connect(word, &QLineEdit::textEdited, this, [this] { missing->setText(""); });
    missing = label("", "muted");
    new QShortcut(QKeySequence(QKeySequence::Find), this, [this] { word->setFocus(); });
    view = new QPlainTextEdit;
    view->setReadOnly(true);
    view->setMaximumBlockCount(5000);
    QPalette colors = view->palette();  // 찾기 칸에 커서가 있어도 찾은 글자가 또렷하게 보이게 함
    for (QPalette::ColorRole role : {QPalette::Highlight, QPalette::HighlightedText})
        colors.setColor(QPalette::Inactive, role, colors.color(QPalette::Active, role));
    view->setPalette(colors);
    view->setFont(QFontDatabase::systemFont(QFontDatabase::FixedFont));
    auto *lay = new QVBoxLayout(this);
    lay->setContentsMargins(18, 16, 18, 16);
    lay->addLayout(row({kind, missing, word, button("이전", [this] { findWord(); }), button("다음", [this] { findWord(false); }),
                        button("닫기", [this] { accept(); })}, 1));
    lay->addWidget(view);
    timer = new QTimer(this);
    timer->setInterval(1000);
    connect(timer, &QTimer::timeout, this, [this] { load(); });
    connect(this, &QDialog::finished, timer, &QTimer::stop);
    timer->start();
    load();
}

void LogDialog::switchKind() {
    rows.reset();
    loading = false;
    load();
}

void LogDialog::load() {
    if (loading)
        return;
    loading = true;
    QString k = kind->currentData().toString();
    QJsonObject args{{"id", site["id"]}, {"kind", k}, {"lines", 500}};
    auto done = [this, k](const QString &text, bool isFailed) {
        if (k != kind->currentData().toString())  // 종류를 바꾸기 전에 물은 답
            return;
        loading = false;
        if (isFailed) {
            rows.reset();
            view->setPlainText(text);
        } else {
            showText(text);
        }
    };
    inBackground(this, [args] { return Backend::post("logs", args).toObject().value("text").toString(); },
                 [done](const QString &t) { done(t, false); }, [done](const QString &m) { done(m, true); });
}

void LogDialog::showText(const QString &text) {
    // 맨 아래를 보고 있을 때만 따라 내려가고, 위를 읽는 중이면 그 자리에 둠
    QStringList fresh = text.isEmpty() ? QStringList() : text.split('\n');
    if (rows && fresh == *rows)
        return;
    std::optional<QStringList> old = rows;
    rows = fresh;
    qsizetype same = 0;
    if (old && !old->isEmpty()) {
        for (qsizetype n = qMin(old->size(), fresh.size()); n > 0; --n) {
            if (old->mid(old->size() - n) == fresh.mid(0, n)) {
                same = n;
                break;
            }
        }
    }
    if (same) {
        view->appendPlainText(fresh.mid(same).join('\n'));
        return;
    }
    view->setPlainText(text.isEmpty() ? QStringLiteral("기록이 없습니다.") : text);
    view->verticalScrollBar()->setValue(view->verticalScrollBar()->maximum());
}

void LogDialog::findWord(bool up) {
    // 최근 기록이 아래에 있으므로 아래에서 위로 찾음. 끝에 닿으면 반대쪽 끝에서 이어 찾음
    QString w = word->text();
    if (w.isEmpty())
        return;
    QTextDocument::FindFlags how = up ? QTextDocument::FindBackward : QTextDocument::FindFlags();
    QTextDocument *doc = view->document();
    QTextCursor cursor = view->textCursor();
    if (!cursor.hasSelection())
        cursor.movePosition(up ? QTextCursor::End : QTextCursor::Start);
    QTextCursor hit = doc->find(w, cursor, how);
    if (hit.isNull()) {
        cursor.movePosition(up ? QTextCursor::End : QTextCursor::Start);
        hit = doc->find(w, cursor, how);
    }
    missing->setText(hit.isNull() ? "찾는 글자가 없습니다." : "");
    if (!hit.isNull())
        view->setTextCursor(hit);
}

QPixmap qrPixmap(const QString &text, int size) {
    auto qr = qrModules(text);
    const int border = 4, size0 = int(qr.size()), n = size0 + border * 2;
    QImage img(n, n, QImage::Format_RGB32);
    img.fill(0xFFFFFFFF);
    for (int y = 0; y < size0; ++y) {
        for (int x = 0; x < size0; ++x)
            if (qr[y][x])
                img.setPixel(x + border, y + border, 0xFF000000);
    }
    // 화소가 흐려지지 않게 정수배로 키움. Retina 에서도 또렷하게 세 배로 그려 줄여 보임
    int scaled = n * (size * 3 / n);
    QPixmap pix = QPixmap::fromImage(img.scaled(scaled, scaled));
    pix.setDevicePixelRatio(3);
    return pix;
}

ShareDialog::ShareDialog(QWidget *parent, const QString &name, const QJsonObject &share) : QDialog(parent) {
    setWindowTitle(QStringLiteral("%1 공유").arg(name));
    auto *cards = new QHBoxLayout;
    cards->setSpacing(28);
    QJsonObject ca = obj(share["ca"]);
    if (!ca.isEmpty()) {
        QString sha = ca["sha256"].toString();
        QStringList parts;
        for (int i = 0; i < 95; i += 48)
            parts << sha.mid(i, 48);
        cards->addLayout(card("1. CA 인증서 설치", ca["url"].toString(), "지문(SHA-256)\n" + parts.join("\n")));
    }
    cards->addLayout(card(ca.isEmpty() ? "사이트 열기" : "2. 사이트 열기", share["url"].toString()));
    auto *lay = new QVBoxLayout(this);
    lay->setContentsMargins(24, 20, 24, 18);
    lay->setSpacing(16);
    lay->addLayout(cards);
    lay->addLayout(row({button("닫기", [this] { accept(); })}, 0));
}

QVBoxLayout *ShareDialog::card(const QString &title, const QString &url, const QString &noteText) {
    auto *box = new QVBoxLayout;
    box->setSpacing(8);
    box->addWidget(label(title, "section"));
    auto *pic = new QLabel;
    pic->setPixmap(qrPixmap(url));
    pic->setAccessibleName(QStringLiteral("%1 QR 코드").arg(url));
    box->addWidget(pic);
    for (const auto &[t, name] : {std::pair<QString, QString>{url, ""}, {noteText, "muted"}}) {
        if (!t.isEmpty()) {
            QLabel *w = label(t, name);
            w->setTextInteractionFlags(Qt::TextSelectableByMouse);
            box->addWidget(w);
        }
    }
    box->addStretch();
    return box;
}

UpdateDialog::UpdateDialog(QWidget *parent, const Release &release, const QString &target, const QString &current)
    : QDialog(parent), release(release), target(target) {
    setWindowTitle("업데이트");
    resize(560, 440);
    auto *notes = new QTextBrowser;
    notes->setOpenExternalLinks(true);
    notes->setMarkdown(release.notes.isEmpty() ? QStringLiteral("릴리스 노트가 없습니다.") : release.notes);
    note = label(how(), "muted", true);
    bar = new QProgressBar;
    bar->setTextVisible(false);
    bar->setVisible(false);
    skip = button("이 버전 건너뛰기", [this] { doSkip(); });
    later = button("나중에", [this] { reject(); });
    go = !target.isEmpty() && !release.url.isEmpty() ? button("지금 업데이트", [this] { start(); }, "primary")
                                                     : button("릴리스 페이지 열기", [this] { page(); }, "primary");
    auto *lay = new QVBoxLayout(this);
    lay->setContentsMargins(20, 18, 20, 18);
    lay->setSpacing(10);
    lay->addWidget(label(QStringLiteral("새 버전 %1 이 나왔습니다").arg(release.version), "title"));
    lay->addWidget(label(QStringLiteral("지금 버전 %1").arg(current), "muted"));
    lay->addWidget(notes, 1);
    lay->addWidget(note);
    lay->addWidget(bar);
    lay->addLayout(row({skip, later, go}, 1));
    poller = new QTimer(this);
    poller->setInterval(1000);
    connect(poller, &QTimer::timeout, this, [this] { poll(); });
}

QString UpdateDialog::how() const {
    if (!target.isEmpty() && !release.url.isEmpty())
        return "새 버전을 받은 뒤 프로그램을 바꾸고 다시 엽니다. 그동안 사이트가 몇 초에서 몇십 초 끊깁니다.\n"
               "이 앱의 MCP에 연결된 Claude Code·Codex는 연결이 끊기므로 업데이트한 뒤 다시 열어 주세요.";
    // rust/hsm/src/update.rs 의 by_scoop 과 같은 기준
    if (QCoreApplication::applicationDirPath().contains("/scoop/apps/", Qt::CaseInsensitive))
        return "Scoop으로 설치하셨으므로 Scoop으로 업데이트해 주세요. 앱을 「모두 끄고 닫기」로 끝낸 뒤 터미널에서 "
               "scoop update 와 scoop update " + QCoreApplication::applicationDirPath().section("/apps/", 1).section('/', 0, 0) + " 를 차례로 실행합니다.";
    if (!Backend::frozen())
        return "소스로 실행 중이라 자동으로 바꾸지 않습니다. 저장소를 pull 해서 올려 주세요.";
    if (release.url.isEmpty())
        return "이 릴리스에는 이 컴퓨터에 맞는 파일이 없습니다.";
    return "프로그램이 있는 폴더에 쓸 수 없어 자동으로 바꾸지 못합니다. 맥은 앱을 응용 프로그램 폴더로 옮긴 뒤 다시 열어 주세요.";
}

static void openReleases() {
    QDesktopServices::openUrl(QUrl("https://github.com/leekh4232/mallang-site-manager/releases/latest"));
}

void UpdateDialog::page() {
    openReleases();
    reject();
}

void UpdateDialog::doSkip() {
    QString version = release.version;
    // 예전 창은 파일에 바로 적었음. 이제 hsm 이 적으므로 결과를 기다리지 않음
    inBackground(qApp, [version] { Backend::updateSkip(version); }, [] {}, [](const QString &) {});
    reject();
}

void UpdateDialog::reject() {
    if (installing)
        return;
    *stop = true;
    poller->stop();
    if (asked) {  // 받는 중이면 hsm 에 그만두라고 함
        inBackground(qApp, [] { Backend::updateCancel(); }, [] {}, [](const QString &) {});
    }
    QDialog::reject();
}

void UpdateDialog::start() {
    for (QPushButton *w : {go, skip})
        w->setEnabled(false);
    later->setText("취소");
    bar->setVisible(true);
    note->setText("새 버전을 받는 중");
    QString version = release.version;
    asked = true;
    inBackground(this, [version, stop = stop] {
        Backend::updateDownload(version);
        if (*stop)  // 취소가 받기 시작보다 먼저 닿았음
            Backend::updateCancel();
    }, [this] { poller->start(); }, [this](const QString &m) { failed(m); });
}

void UpdateDialog::poll() {
    // hsm 이 받는 동안 1초마다 진행을 물음
    if (polling)
        return;
    polling = true;
    inBackground(this, [] { return Backend::updateJob(); }, [this](const UpdateJob &j) {
        polling = false;
        if (*stop || !poller->isActive())
            return;
        bar->setValue(j.percent);
        if (j.running)
            return;
        poller->stop();
        if (j.ok.value_or(false))
            downloaded(j.path);
        else
            failed(j.error.isEmpty() ? QStringLiteral("업데이트 파일을 받지 못함") : j.error);
    }, [this](const QString &m) {
        polling = false;
        poller->stop();
        failed(m);
    });
}

void UpdateDialog::downloaded(const QString &path) {
    if (*stop)
        return;
    installing = true;
    asked = false;
    later->setEnabled(false);
    note->setText("사이트를 멈추고 프로그램을 바꾸는 중");
    // 관리자도 같은 프로그램이라 hsm 이 스스로 끝나고, 보조 스크립트가 관리자와 이 창이 끝나길 기다려 바꾼 뒤 다시 엶
    inBackground(this, [path] { Backend::updateInstall(path); }, [this] { accept(); }, [this](const QString &m) { installFailed(m); });
}

void UpdateDialog::installFailed(const QString &message) {
    installing = false;
    inBackground(qApp, [] { Backend::startUp(); }, [] {}, [](const QString &) {});
    failed(message);
}

void UpdateDialog::failed(const QString &message) {
    if (*stop)
        return;
    asked = false;
    for (QPushButton *w : {go, skip, later})
        w->setEnabled(true);
    later->setText("나중에");
    bar->setVisible(false);
    note->setText(message);
}

// ---- 사이트 목록

// 카드의 주소 링크. 보이는 글의 // 뒤에 줄바꿈을 막는 글자(U+2060)를 넣어 http:// 만 앞줄에 남지 않게 함
static QString siteLink(const QString &url) {
    QString shown = rstrip(url, '/');
    // 긴 주소는 아무 데서나 줄을 바꿀 수 있게 함(U+200B). 바꾸지 못하면 단추를 창 밖으로 밀어냄
    if (shown.size() > 40) {
        for (int i = shown.size() - 1; i > 8; --i)
            shown.insert(i, QChar(0x200B));
    }
    return QStringLiteral("<a href=\"%1\">%2</a>").arg(escapeHtml(url), escapeHtml(shown).replace("//", QStringLiteral("//\u2060")));
}

// 카드의 정보 줄. 줄이 길면 · 뒤에서 바뀜
static QString infoLine(const QStringList &parts) {
    return parts.join("&nbsp;&nbsp;·&nbsp; ");
}

SiteCard::SiteCard(Window *window, const QJsonObject &s) {
    setObjectName("card");
    key = "site " + s["id"].toString();
    QString st = s["state"].toString();
    bool on = st != "stopped";
    auto [text, color] = stateOf(st);
    QLabel *name = label(escapeHtml(s["id"].toString()), "name");
    QLabel *state = label(QStringLiteral("● %1").arg(text));
    state->setStyleSheet(QStringLiteral("color: %1; font-weight: 600;").arg(color));
    actions = {on ? button("중지", [window, s] { window->act("stop", s); }) : button("시작", [window, s] { window->act("start", s); }, "primary")};
    if (on)
        actions << button("재시작", [window, s] { window->act("restart", s); });
    QList<QWidget *> buttons;
    for (QPushButton *b : actions)
        buttons << b;
    buttons << button("로그", [window, s] { LogDialog(window, s).exec(); });
    if (on)
        buttons << button("QR 코드", [window, s] { window->share(s); });
    buttons << button("설정", [window, s] { window->edit(s); });

    QStringList where;
    if (on) {
        where << siteLink(s["url"].toString());
        if (truthy(s["lanUrl"]))
            where << siteLink(s["lanUrl"].toString());
    } else {
        where << QStringLiteral("포트 %1").arg(str(s["port"]));
    }
    QStringList parts = QStringList{kindName(s["kind"].toString())} + where;
    if (truthy(s["authUser"]))
        parts << "비밀번호 보호";
    if (truthy(s["certExpires"]))
        parts << QStringLiteral("인증서 %1까지").arg(s["certExpires"].toString());
    QLabel *info = label(infoLine(parts), "muted", true);
    info->setTextFormat(Qt::RichText);
    info->setOpenExternalLinks(true);
    auto *lay = new QGridLayout(this);
    lay->setContentsMargins(18, 14, 18, 14);
    lay->setVerticalSpacing(6);
    lay->setColumnStretch(0, 1);
    lay->addLayout(row({name, state, label()}, 2), 0, 0);
    lay->addLayout(row(buttons), 0, 1);
    lay->addWidget(info, 1, 0);
    lay->addLayout(row(window->editors(s["dir"].toString()), 0), 1, 1);
    QList<QPair<QString, QString>> notes;
    if (truthy(s["message"]))
        notes << qMakePair(s["message"].toString(), color);
    for (const QJsonValue &w : s["warnings"].toArray())
        notes << qMakePair(w.toString(), ORANGE);
    for (int i = 0; i < notes.size(); ++i)
        lay->addWidget(colored(notes[i].first, notes[i].second), 2 + i, 0, 1, 2);
    if (st == "error") {
        QString dir = s["dir"].toString(), id = s["id"].toString();
        lay->addLayout(row({button("Claude에게 맡기기", window->opener([dir, id] { Backend::fixWithClaude(dir, id); }), "primary")}, 0),
                       2 + int(notes.size()), 0, 1, 2);
    }
}

VhostCard::VhostCard(Window *window, const QJsonObject &v, bool on) {
    setObjectName("card");
    key = "vhost " + v["id"].toString() + v["name"].toString() + str(v["port"]);
    QLabel *state = label(on ? "● 실행 중" : "● 중지됨");
    state->setStyleSheet(QStringLiteral("color: %1; font-weight: 600;").arg(on ? GREEN : GRAY));
    QStringList parts{"Apache 가상 호스트", on ? siteLink(v["url"].toString())
                                                : QStringLiteral("포트 %1").arg(str(v["port"]))};
    if (!truthy(v["root"]))
        parts << "문서 폴더 없음";
    if (!truthy(v["managed"]))
        parts << "직접 만든 설정";
    QLabel *info = label(infoLine(parts), "muted", true);
    info->setToolTip(v["root"].toString());
    info->setTextFormat(Qt::RichText);
    info->setOpenExternalLinks(true);
    if (!on)
        actions << button("Apache 시작", [window] { window->startApache(); }, "primary");
    auto *lay = new QGridLayout(this);
    lay->setContentsMargins(18, 14, 18, 14);
    lay->setVerticalSpacing(6);
    lay->setColumnStretch(0, 1);
    QString name = truthy(v["name"]) ? v["name"].toString() : QStringLiteral("(이름 없음)");
    lay->addLayout(row({elided(name, "name"), state, label()}, 2), 0, 0);
    QList<QWidget *> top;
    for (QPushButton *b : actions)
        top << b;
    top << button("설정", [window, v] { window->vhost(v); });
    lay->addLayout(row(top, 0), 0, 1);
    lay->addWidget(info, 1, 0);
    if (truthy(v["root"]))
        lay->addLayout(row(window->editors(v["root"].toString()), 0), 1, 1);
}

Window::Window() {
    setWindowTitle(TITLE);
    resize(860, 560);

    add = button("사이트 추가", [this] { edit(std::nullopt); }, "primary");
    add->setEnabled(false);
    note = colored("", RED);
    wake = button("다시 켜기", [this] { boot(); }, "primary");
    note->hide();
    wake->hide();
    setAcceptDrops(true);
    list = new QVBoxLayout;
    list->setSpacing(10);
    list->setContentsMargins(0, 0, 0, 0);
    list->addWidget(label("관리자를 켜는 중입니다.", "muted"));
    list->addStretch();
    auto *inner = new QWidget;
    inner->setLayout(list);
    auto *scroll = new QScrollArea;
    scroll->setWidget(inner);
    scroll->setWidgetResizable(true);
    scroll->setFrameShape(QFrame::NoFrame);

    // 예전 창은 여기서 등록 파일을 바로 읽었음. 이제 hsm 에 물어 관리자가 뜬 뒤에 채움
    autoStart = new QCheckBox("로그인할 때 자동 시작");
    connect(autoStart, &QCheckBox::toggled, this, [this](bool on) { setAutostart(on); });
    // 버전은 hsm 이 list 로 알려 줌. 그 전에는 함께 빌드한 버전을 보임
    check = button(QStringLiteral("v%1 · 업데이트 확인").arg(version), [this] { checkUpdate(true); });

    auto *body = new QWidget;
    auto *lay = new QVBoxLayout(body);
    lay->setContentsMargins(24, 18, 24, 16);
    lay->setSpacing(14);
    certs = button("인증서", [this] { openCerts(); });
    certs->setEnabled(false);
    apache = button("Apache · PHP 설정", [this] { openApache(); });
    apache->setEnabled(false);
    addHost = button("가상 호스트 추가", [this] { vhost(std::nullopt); });
    addHost->hide();
    lay->addLayout(row({label(TITLE, "brand"), certs, apache, addHost, add}, 1));
    auto *notice = new QHBoxLayout;
    notice->addWidget(note, 1);
    notice->addWidget(wake);
    lay->addLayout(notice);
    lay->addWidget(scroll, 1);
    lay->addLayout(row({autoStart, button("모두 끄고 닫기", [this] { shutDown(); }), button("MCP 등록", [this] { openMcp(); }),
                        button("불편한 점 보내기", [this] { FeedbackDialog(this).exec(); }), check}, 1));
    setCentralWidget(body);
    // 맥은 화면 맨 위 메뉴 막대에, 윈도우는 창 위쪽에 보임
    menuBar()->addMenu("도움말")->addAction("사용법", [] { QDesktopServices::openUrl(QUrl("https://hossam.kr/apps/mallang-site-manager/manual.html")); });

    timer = new QTimer(this);
    timer->setInterval(2000);
    connect(timer, &QTimer::timeout, this, [this] { refresh(); });
    boot();
}

void Window::boot() {
    // 관리자를 켬. 이미 켜져 있으면 그대로 둠
    if (starting)
        return;
    starting = true;
    wake->setEnabled(false);
    auto done = [this] {
        starting = false;
        wake->setEnabled(true);
    };
    inBackground(this, [] { Backend::startUp(); }, [this, done] { done(); started(); }, [this, done](const QString &m) { done(); say(m); });
}

void Window::open(bool check) {
    bool hidden = !isVisible(), minimized = isMinimized();
    setWindowState(windowState() & ~Qt::WindowMinimized);
    show();
    toFront();
#ifdef Q_OS_MACOS
    if (minimized)  // 맥은 Dock 에서 펼치는 중인 창의 활성화 요청을 무시하므로, 펼치기 시작한 뒤 한 번 더 요청함
        QTimer::singleShot(200, this, [this] { toFront(); });
#else
    Q_UNUSED(minimized);
#endif
    if (isLost || (hidden && !ready)) {
        boot();
    } else if (hidden) {
        refresh();
        if (check)
            news();
    }
}

void Window::toFront() {
    QWidget *top = QApplication::activeModalWidget() ? QApplication::activeModalWidget() : this;
    top->raise();
    top->activateWindow();
}

void Window::started() {
    ready = true;
    add->setEnabled(true);
    apache->setEnabled(true);
    certs->setEnabled(true);
    refresh();
    timer->start();
    loadAutostart();
    if (isVisible())
        news();
}

void Window::news() {
    // 지난 업데이트의 실패나 새 버전을 알림
    inBackground(this, [] { return Backend::updateError(); }, [this](const QString &error) {
        if (!error.isEmpty())
            QMessageBox::warning(this, "업데이트 실패",
                                 QStringLiteral("업데이트하지 못해 원래 버전(%1)으로 다시 열었습니다.\n\n%2").arg(version, error));
        else
            checkUpdate(false);
    }, [this](const QString &) { checkUpdate(false); });
}

void Window::say(const QString &message) {
    note->setText(message);
    note->setVisible(!message.isEmpty());
}

void Window::refresh() {
    if (loading)
        return;
    timer->setInterval(isVisible() && !isMinimized() ? 2000 : 5000);
    loading = true;
    inBackground(this, [] { return Backend::post("list").toObject(); },
                 [this](const QJsonObject &d) {
                     setVersion(d["version"].toString());
                     if (d["notice"].isString() && isVisible())
                         showNotice();
                     // 트레이에서 자동 시작을 바꾸면 따라감(hsm 이 list 답에 autostart 를 넣을 때. NEEDS.md)
                     if (d["autostart"].isBool() && autoStart->isEnabled())
                         showAutostart(d["autostart"].toBool());
                     // 앱을 설치하거나 지우면 단추를 새로 그림
                     if (d["apps"].toObject() != apps) {
                         apps = d["apps"].toObject();
                         shown.reset();
                     }
                     showSites(d["sites"].toArray(), d["apache"]);
                 }, [this](const QString &m) { lost(m); });
}

void Window::showNotice() {
    inBackground(this, [] { return Backend::notice(); }, [this](const QString &text) {
        if (!text.isEmpty())
            QMessageBox::warning(this, "확인해 주세요", text);
    }, [](const QString &) {});
}

void Window::lost(const QString &message) {
    loading = false;
    isLost = true;
    say(message);
    wake->show();
}

void Window::showSites(const QJsonArray &sites, const QJsonValue &newHosts) {
    loading = false;
    if (isLost) {
        isLost = false;
        say();
        wake->hide();
    }
    QJsonValue h = newHosts.isObject() ? newHosts : QJsonValue();
    if (shown && sites == *shown && h == hosts)
        return;
    std::optional<Spot> spot = focused();
    if (spot && pressed)  // 누른 단추를 꺼 두어 초점이 옆으로 밀려나 있음
        spot = pressed;
    if (!acting)
        pressed.reset();
    shown = sites;
    hosts = h;
    QJsonObject ho = h.toObject();
    addHost->setVisible(h.isObject());
    while (QLayoutItem *item = list->takeAt(0)) {
        if (QWidget *w = item->widget()) {
            w->hide();
            w->deleteLater();
        }
        delete item;
    }
    for (const QJsonValue &s : sites)
        list->addWidget(new SiteCard(this, s.toObject()));
    for (const QJsonValue &v : ho["vhosts"].toArray())
        list->addWidget(new VhostCard(this, v.toObject(), ho["running"].toBool()));
    if (sites.isEmpty() && ho["vhosts"].toArray().isEmpty()) {
        QLabel *empty = label("등록한 사이트가 없습니다.\n「사이트 추가」에서 폴더를 고르면 바로 열 수 있습니다.\n폴더를 이 창에 끌어다 놓아도 됩니다.", "muted");
        empty->setAlignment(Qt::AlignCenter);
        empty->setMinimumHeight(220);
        list->addWidget(empty);
    }
    list->addStretch();
    if (acting)
        lockActions();
    if (spot)
        restoreFocus(*spot);
}

std::optional<Window::Spot> Window::focused() const {
    auto *b = qobject_cast<QPushButton *>(focusWidget());
    auto *card = b ? qobject_cast<Card *>(b->parentWidget()) : nullptr;
    return card ? std::optional(Spot{card->key, b->text()}) : std::nullopt;
}

void Window::restoreFocus(const Spot &spot) {
    for (int i = 0; i < list->count(); ++i) {
        auto *card = qobject_cast<Card *>(list->itemAt(i)->widget());
        if (!card || card->key != spot.card)
            continue;
        QPushButton *to = nullptr;
        for (QPushButton *b : card->findChildren<QPushButton *>()) {
            // 「중지」를 누르면 「시작」으로 바뀌므로, 같은 단추가 없으면 칸의 첫 단추
            if (b->isEnabled() && (!to || b->text() == spot.button))
                to = b;
        }
        if (to)
            to->setFocus();
        return;
    }
}

void Window::lockActions() {
    for (int i = 0; i < list->count(); ++i) {
        if (auto *card = qobject_cast<Card *>(list->itemAt(i)->widget())) {
            for (QPushButton *b : card->actions)
                b->setEnabled(false);
        }
    }
}

std::function<void()> Window::opener(std::function<void()> work) {
    // 다른 프로그램을 여는 단추가 할 일. 실패하면 알림
    return [this, work] { inBackground(this, work, [this] { say(); }, [this](const QString &m) { say(m); }); };
}

QList<QWidget *> Window::editors(const QString &dir) {
    auto app = [this, dir](const QString &text, const QString &key, const QString &name) {
        QPushButton *b = button(text, opener([key, dir] { Backend::openApp(key, dir); }));
        // 아직 모르면(목록을 받기 전) 누를 수 있게 둠
        if (!apps.value(key).toBool(true)) {
            b->setEnabled(false);
            b->setToolTip(QStringLiteral("이 컴퓨터에 %1 앱이 설치되어 있지 않습니다.").arg(name));
        }
        return b;
    };
    return {button("VS Code로 열기", opener([dir] { Backend::openVscode(dir); })),
            app("Claude Desktop으로 열기", "claude", "Claude Desktop"), app("ChatGPT로 열기", "chatgpt", "ChatGPT")};
}

// ---- Apache 의 가상 호스트

void Window::vhost(const std::optional<QJsonObject> &v) {
    say();
    if (VhostDialog(this, v).exec())
        refresh();
}

void Window::startApache() {
    request("apache_control", {{"action", "start"}});
}

// ---- 폴더 끌어다 놓기

QString Window::dropped(const QMimeData *data) const {
    // 폴더 하나일 때만 그 경로
    QList<QUrl> urls = data->urls();
    QString path = urls.size() == 1 ? rstrip(urls[0].toLocalFile(), '/') : QString();
    return !path.isEmpty() && add->isEnabled() && QFileInfo(path).isDir() ? path : QString();
}

void Window::dragEnterEvent(QDragEnterEvent *event) {
    if (!dropped(event->mimeData()).isEmpty())
        event->acceptProposedAction();
}

void Window::dropEvent(QDropEvent *event) {
    QString path = dropped(event->mimeData());
    if (path.isEmpty())
        return;
    event->acceptProposedAction();
    // 끌어 놓기가 끝난 뒤에 열어야 Finder·탐색기가 기다리지 않음. 짐작은 hsm 이 하므로 저절로 뒤에 열림
    inBackground(this, [path] { return Backend::detect(path); },
                 [this](const QJsonObject &preset) { edit(std::nullopt, preset); }, [this](const QString &m) { say(m); });
}

void Window::act(const QString &name, const QJsonObject &s) {
    request(name, {{"id", s["id"]}});
}

void Window::request(const QString &name, const QJsonObject &args) {
    // 같은 단추를 거듭 누르지 못하게 하고, 끝나면 목록을 새로 그려 되살림. 그 사이 목록이 바뀌어 새로 그려도 꺼 둠
    if (!acting)
        pressed = focused();
    ++acting;
    lockActions();
    auto done = [this](const QString &message) {
        --acting;
        say(message);
        shown.reset();
        refresh();
    };
    inBackground(this, [name, args] { return Backend::post(name, args); }, [done](const QJsonValue &) { done(""); }, done);
}

void Window::edit(const std::optional<QJsonObject> &s, const QJsonObject &preset) {
    auto showDialog = [this, preset](const std::optional<QJsonObject> &site) {
        say();
        if (EditDialog(this, site, preset).exec())
            refresh();
    };
    if (s) {
        QJsonValue id = (*s)["id"];
        inBackground(this, [id] { return Backend::post("get", {{"id", id}}).toObject(); },
                     [showDialog](const QJsonObject &site) { showDialog(site); }, [this](const QString &m) { say(m); });
    } else {
        showDialog(std::nullopt);
    }
}

void Window::openApache() {
    ApacheDialog(this).exec();
    refresh();
}

void Window::openCerts() {
    CertsDialog(this).exec();
    refresh();
}

void Window::openMcp() {
    McpDialog(this).exec();
}

void Window::share(const QJsonObject &s) {
    QJsonValue id = s["id"];
    inBackground(this, [id] { return Backend::post("share", {{"id", id}}).toObject(); },
                 [this, id](const QJsonObject &r) { ShareDialog(this, id.toString(), r).exec(); }, [this](const QString &m) { say(m); });
}

void Window::showAutostart(bool on) {
    // 지금 상태를 보이기만 함. 사용자가 바꾼 것으로 받아 다시 등록하지 않게 신호를 막음
    QSignalBlocker quiet(autoStart);
    autoStart->setChecked(on);
}

void Window::loadAutostart() {
    inBackground(this, [] { return Backend::autostartEnabled(); }, [this](bool on) { showAutostart(on); }, [](const QString &) {});
}

void Window::setAutostart(bool on) {
    autoStart->setEnabled(false);
    timer->stop();
    auto done = [this](const QString &message) {
        autoStart->setEnabled(true);
        timer->start();
        say(message);
        loadAutostart();
    };
    inBackground(this, [on] { Backend::setAutostart(on); }, [done] { done(""); }, done);
}

void Window::shutDown() {
    open(false);
    if (QApplication::activeModalWidget())
        return;
    if (QMessageBox::question(this, "모두 끄기", "관리자와 모든 사이트를 끌까요?\n창만 닫으면 사이트는 계속 열려 있습니다.") != QMessageBox::Yes)
        return;
    timer->stop();
    setEnabled(false);
    inBackground(this, [] { Backend::shutDown(); }, [] { QApplication::quit(); }, [this](const QString &m) {
        setEnabled(true);
        say(m);
    });
}

void Window::setVersion(const QString &v) {
    if (v.isEmpty() || v == version)
        return;
    version = v;
    check->setText(QStringLiteral("v%1 · 업데이트 확인").arg(version));
}

void Window::checkFromTray() {
    // 트레이 「업데이트 확인」. 다른 창이 떠 있으면 그 창을 앞으로만 가져옴
    open(false);
    if (!QApplication::activeModalWidget())
        checkUpdate(true);
}

void Window::checkUpdate(bool manual) {
    // 창을 열 때의 자동 확인(manual=false)은 새 버전이 있을 때만 알리고 나머지는 조용히 넘어감
    check->setEnabled(false);
    inBackground(this, [manual] { return Backend::updateCheck(manual); }, [this, manual](const UpdateFound &found) {
        check->setEnabled(true);
        if (found.release) {
            if (UpdateDialog(this, *found.release, found.target, version).exec())
                QApplication::quit();
        } else if (manual) {
            QMessageBox::information(this, "업데이트 확인", QStringLiteral("지금 버전 %1 이 가장 새 버전입니다.").arg(version));
        }
    }, [this, manual](const QString &message) {
        check->setEnabled(true);
        if (!manual)
            return;
        QMessageBox box(QMessageBox::Warning, "업데이트 확인", message + "\n릴리스 페이지에서 새 버전이 있는지 볼 수 있습니다.", QMessageBox::Close, this);
        QPushButton *page = box.addButton("릴리스 페이지 열기", QMessageBox::AcceptRole);
        box.exec();
        if (box.clickedButton() == page)
            openReleases();
    });
}
