// Apache 의 가상 호스트, 서버 설정, 모듈과 PHP 설정, 확장을 다루는 창(hsm/gui_apache.py)
#pragma once

#include "backend.h"
#include "common.h"

#include <optional>

class QCheckBox;
class QPlainTextEdit;
class QTabWidget;
class QTimer;

// 자주 쓰는 확장. 이름을 직접 적어도 됨
extern const QList<QPair<QString, QString>> POPULAR;

// php_schema 를 못 받을 때 쓰는 PHP 설정 항목(hsm/php.py 의 SETTINGS). 차례가 화면의 차례
extern const QList<PhpField> SETTINGS;

class VhostDialog : public Form {
public:
    VhostDialog(QWidget *parent, const std::optional<QJsonObject> &v);
    QJsonObject values();

private:
    void failed(const QString &message);
    void doSave();
    void doRemove();
    std::optional<QJsonObject> v;
    QLineEdit *name, *port, *root, *aliases, *cert, *key;
    QCheckBox *htaccess, *indexes, *tls;
    QLabel *fail;
    QPushButton *save;
};

class ApacheDialog : public Form {
public:
    explicit ApacheDialog(QWidget *parent);
    void reject() override;
    void say(const QString &message = QString());
    void load(const QString &message = QString());  // message: 읽은 뒤 보일 오류
    void showData(const QJsonObject &d, const QString &message = QString());

    QTabWidget *tabs;

private:
    void doIt(const QString &name, const QJsonObject &args);
    void done(const QString &message);
    struct Page {
        QString title;
        void (ApacheDialog::*make)(const QJsonObject &);
        QJsonValue shown;       // 이 탭이 보이는 내용. 바뀌었을 때만 탭을 다시 만들어 적던 값을 지킴
        QStringList before;     // 만들었을 때 칸에 든 값
        bool edits;             // 저장 단추를 눌러야 적용되는 칸이 있음
    };
    void showPage(int i, const QJsonValue &fresh);
    void showJob(const QJsonObject &job);
    void server(const QJsonObject &d);
    void switches(const QList<std::tuple<QString, bool, std::function<void(bool)>>> &items, int columns);
    void modules(const QJsonObject &d);
    bool phpProblem(const QJsonObject &p);
    void php(const QJsonObject &d);
    void extensions(const QJsonObject &d);
    void uninstall(const QString &name);
    void poll();

    QJsonObject data;
    QList<PhpField> schema;  // php_schema. 처음 열 때 한 번 받음
    bool busy = false;
    QLabel *state, *note, *foot;
    QList<QPair<QString, QPushButton *>> controls;
    QList<Page> pages;
    QPointer<QPlainTextEdit> log;   // 확장 탭을 다시 만들면 바뀜
    QPointer<QWidget> pressed;      // 바꾸는 동안 탭이 꺼져 초점을 잃으므로 끝나면 돌려줌
    QTimer *timer;
};
