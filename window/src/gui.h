// 관리 창(hsm/gui.py). 관리자와 다른 프로세스로 뜨고, 창을 닫으면 프로세스가 끝남. 트레이는 hsm 이 맡음
#pragma once

#include "backend.h"
#include "common.h"

#include <QFrame>
#include <QMainWindow>
#include <memory>
#include <optional>

class QCheckBox;
class QComboBox;
class QMimeData;
class QPlainTextEdit;
class QProgressBar;
class QScrollArea;
class QTimer;

// (종류, 화면에 보일 이름). 차례가 콤보 상자의 차례
extern const QList<QPair<QString, QString>> KINDS;
QString kindName(const QString &kind);
// (보일 글, 색)
QPair<QString, QString> stateOf(const QString &state);

// ---- 사이트 추가·설정

class EditDialog : public Form {
public:
    // preset: 새로 추가할 때 미리 채울 값
    EditDialog(QWidget *parent, const std::optional<QJsonObject> &site, const QJsonObject &preset = QJsonObject());
    QJsonObject values();  // 잘못 적었으면 HsmError

    QLineEdit *id, *dir, *root, *entry, *port, *user, *password, *cert, *key, *caCert, *caPort, *dataDir, *body, *concurrent;
    QComboBox *kind, *issued;
    QCheckBox *lan, *reload, *useAuth, *useTls, *more;
    QPlainTextEdit *vars;
    QLabel *fail;
    QPushButton *remove, *save;

private:
    void sync();
    void showIssued(const QJsonArray &certs);
    void failed(const QString &message);
    void doSave();
    void doRemove();
    std::optional<QJsonObject> site;
    Field *rootField, *entryField, *concurrentField;
    QList<Field *> appFields;
    QWidget *limits;
    QScrollArea *scroll;
};

// ---- 로그, 공유, 업데이트

class LogDialog : public QDialog {
public:
    LogDialog(QWidget *parent, const QJsonObject &site);
    void load();
    void showText(const QString &text);  // 새로 생긴 줄만 뒤에 붙임
    void findWord(bool up = true);

    QComboBox *kind;
    QLineEdit *word;
    QLabel *missing;
    QPlainTextEdit *view;
    QTimer *timer;

private:
    void switchKind();
    QJsonObject site;
    std::optional<QStringList> rows;  // 지금 보이는 기록. 없으면 새로 채움
    bool loading = false;
};

QPixmap qrPixmap(const QString &text, int size = 210);

class ShareDialog : public QDialog {
public:
    ShareDialog(QWidget *parent, const QString &name, const QJsonObject &share);

private:
    QVBoxLayout *card(const QString &title, const QString &url, const QString &note = QString());
};

// accept 로 끝나면 부른 쪽이 프로그램을 바로 끝내야 함(보조 스크립트가 그것을 기다림)
class UpdateDialog : public QDialog {
public:
    // target: 바꿀 대상(update_check 의 target). 없으면 빈 글. current: 지금 버전
    UpdateDialog(QWidget *parent, const Release &release, const QString &target, const QString &current);
    void reject() override;

    QLabel *note;
    QProgressBar *bar;
    QPushButton *skip, *later, *go;

private:
    QString how() const;
    void page();
    void doSkip();
    void start();
    void poll();
    void downloaded(const QString &path);
    void installFailed(const QString &message);
    void failed(const QString &message);
    Release release;
    QString target;
    QTimer *poller;
    bool cancelled = false, polling = false;
};

// ---- 사이트 목록

class Window;

class SiteCard : public QFrame {
    Q_OBJECT
public:
    SiteCard(Window *window, const QJsonObject &s);
    QList<QPushButton *> actions;
};

// Apache 의 가상 호스트. 사이트와 같은 모양으로 목록에 나옴
class VhostCard : public QFrame {
    Q_OBJECT
public:
    VhostCard(Window *window, const QJsonObject &v, bool on);
    QList<QPushButton *> actions;
};

class Window : public QMainWindow {
    Q_OBJECT
public:
    Window();
    void open(bool check = true);
    void say(const QString &message = QString());
    void refresh();
    void showSites(const QJsonArray &sites, const QJsonValue &hosts = QJsonValue());
    std::function<void()> opener(std::function<void()> work);
    QList<QWidget *> editors(const QString &dir);  // 폴더를 다른 프로그램으로 여는 단추들
    void vhost(const std::optional<QJsonObject> &v);
    void startApache();
    void act(const QString &name, const QJsonObject &s);
    void edit(const std::optional<QJsonObject> &s, const QJsonObject &preset = QJsonObject());
    void share(const QJsonObject &s);
    void checkUpdate(bool manual);
    void checkFromTray();
    void started();

    QPushButton *add, *wake, *certs, *apache, *addHost, *check;
    QLabel *note;
    QCheckBox *autoStart;
    QVBoxLayout *list;
    QTimer *timer;

protected:
    void dragEnterEvent(QDragEnterEvent *event) override;
    void dropEvent(QDropEvent *event) override;

private:
    void boot();
    void toFront();
    void news();
    void showNotice();
    void lost(const QString &message);
    QString dropped(const QMimeData *data) const;
    void request(const QString &name, const QJsonObject &args);
    void openApache();
    void openMcp();
    void openCerts();
    void setAutostart(bool on);
    void showAutostart(bool on);
    void loadAutostart();
    void shutDown();

    void setVersion(const QString &v);

    QString version = VERSION;
    std::optional<QJsonArray> shown;
    QJsonValue hosts;  // Apache 의 상태와 가상 호스트. Apache 가 없으면 null
    QJsonObject apps;  // 데스크톱 앱이 설치되어 있는지. 열쇠는 open_app 의 app
    bool loading = false, ready = false, starting = false;
    bool isLost = false;  // 바로 앞 조회가 실패함
};
