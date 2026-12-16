#include "single.h"

#include <QDir>
#include <QElapsedTimer>
#include <QLocalServer>
#include <QLocalSocket>
#include <QLockFile>
#include <QRegularExpression>
#include <QThread>

#ifdef Q_OS_WIN
#define NOMINMAX
#include <windows.h>
#else
#include <fcntl.h>
#include <sys/file.h>
#include <unistd.h>
#endif

QString defaultName(const QString &app) {
    // Python 의 getpass.getuser 와 같은 차례로 찾음
    QString user = "user";
    for (const char *v : {"LOGNAME", "USER", "LNAME", "USERNAME"}) {
        if (!qEnvironmentVariable(v).isEmpty()) {
            user = qEnvironmentVariable(v);
            break;
        }
    }
    return app + "-" + user.replace(QRegularExpression("[^A-Za-z0-9_.-]"), "_");
}

bool notify(const QString &name, const QByteArray &message, double wait) {
#ifdef Q_OS_WIN
    // 사용자가 방금 켠 이쪽이 앞 창 권한을 가졌으므로, 기존 프로그램이 창을 맨 앞으로 올릴 수 있게 넘겨줌
    AllowSetForegroundWindow(ASFW_ANY);
#endif
    QElapsedTimer t;
    t.start();
    while (true) {
        QLocalSocket sock;
        sock.connectToServer(name);
        if (sock.waitForConnected(500)) {
            sock.write(message);
            sock.waitForBytesWritten(1000);
            sock.disconnectFromServer();
            return true;
        }
        if (t.elapsed() >= wait * 1000)
            return false;
        QThread::msleep(200);
    }
}

Instance::Instance(const QString &name, std::unique_ptr<QLockFile> qlock, int fd) : qlock_(std::move(qlock)), fd_(fd) {
    QLocalServer::removeServer(name);  // 강제로 끝난 프로그램이 남긴 소켓 파일(맥)
    server_ = new QLocalServer(this);
    server_->setSocketOptions(QLocalServer::UserAccessOption);
    connect(server_, &QLocalServer::newConnection, this, &Instance::accept);
    server_->listen(name);  // 실패해도 잠금은 쥐었으므로 중복 실행은 막힘
}

Instance::~Instance() {
    server_->close();
#ifndef Q_OS_WIN
    if (fd_ >= 0)
        ::close(fd_);
#endif
}

void Instance::accept() {
    while (server_->hasPendingConnections()) {
        QLocalSocket *sock = server_->nextPendingConnection();
        // 보낸 쪽은 쓰자마자 끊으므로, 연결을 받을 때 이미 와 있는 글도 읽음
        connect(sock, &QLocalSocket::readyRead, this, [this, sock] { read(sock); });
        connect(sock, &QLocalSocket::disconnected, sock, &QObject::deleteLater);
        read(sock);
    }
}

void Instance::read(QLocalSocket *sock) {
    QByteArray data = sock->readAll().trimmed();
    if (!data.isEmpty() && handler_)
        handler_(data);
}

std::unique_ptr<Instance> acquire(QString name, const QByteArray &message, const QString &folder) {
#ifdef Q_OS_MACOS
    if (!folder.isEmpty()) {
        if (!QDir(folder).exists()) {
            QDir().mkpath(folder);
            QFile::setPermissions(folder, QFileDevice::ReadOwner | QFileDevice::WriteOwner | QFileDevice::ExeOwner);
        }
        int fd = ::open(QFile::encodeName(folder + "/" + name + ".lock").constData(), O_RDWR | O_CREAT, 0600);
        QString path = folder + "/" + name + ".sock";
        if (QFile::encodeName(path).size() < 104)  // 유닉스 소켓 경로의 한계. 넘으면 임시 폴더를 씀
            name = path;
        if (fd < 0 || ::flock(fd, LOCK_EX | LOCK_NB) != 0) {
            if (fd >= 0)
                ::close(fd);
            notify(name, message);
            return nullptr;
        }
        return std::make_unique<Instance>(name, nullptr, fd);
    }
#else
    Q_UNUSED(folder);
#endif
    auto lock = std::make_unique<QLockFile>(QDir(QDir::tempPath()).filePath(name + ".lock"));
    lock->setStaleLockTime(0);  // 오래됐다는 이유로는 풀지 않음. 잠근 프로세스가 없을 때만 풂
    if (!lock->tryLock(0)) {
        notify(name, message);
        return nullptr;
    }
    return std::make_unique<Instance>(name, std::move(lock), -1);
}
